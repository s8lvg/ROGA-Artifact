#include "h2o2ram_ffi.h"

#include <omp.h>
#include <tbb/global_control.h>
#include <wmmintrin.h>
#include <tbb/task_arena.h>

#include <cstddef>
#include <cstring>
#include <memory>
#include <mutex>
#include <new>

#include "hash_planner.hpp"
#include "oblivious_operations.hpp"
#include "omap.hpp"
#include "types.hpp"

#ifndef H2O2RAM_KEY_MAX
#define H2O2RAM_KEY_MAX 32
#endif
#ifndef H2O2RAM_VAL_SIZE
#define H2O2RAM_VAL_SIZE 32
#endif

namespace h2o2ram_detail {
constexpr size_t KEY_MAX = H2O2RAM_KEY_MAX;
constexpr size_t VAL_SIZE = H2O2RAM_VAL_SIZE;

// Miss returns a recycled block, usually a copy of another key's slot, so
// the slot carries its index to prove it belongs here.
struct Slot {
  uint64_t index;
  uint64_t key_len;
  uint8_t key[KEY_MAX];
  uint8_t val[VAL_SIZE];
};

static_assert(sizeof(Slot) == 16 + KEY_MAX + VAL_SIZE, "Slot is padded");
static_assert(sizeof(Slot) % 8 == 0,
              "KEY_MAX + VAL_SIZE must be a multiple of 8");

using Map = ORAM::ObliviousMap<uint64_t, Slot>;
using BlockT = ORAM::Block<uint64_t, sizeof(Slot) + sizeof(uint64_t)>;

static_assert(sizeof(BlockT) == sizeof(Slot) + sizeof(uint64_t),
              "Block is padded");
static_assert(offsetof(BlockT, value) == sizeof(uint64_t),
              "Block id must sit directly before value");

// operator[] returns a reference to a Block's value, so its id sits just
// before. Needed to hand unwanted blocks back instead of leaking capacity.
inline uint64_t& block_id_of(Slot& s) {
  auto* p = reinterpret_cast<uint8_t*>(&s) - offsetof(BlockT, value);
  return reinterpret_cast<BlockT*>(p)->id;
}

// ObliviousRAM's own marker for an invalid block.
constexpr uint64_t DEAD_BLOCK = (uint64_t)-1;

// ObliviousRAM doubles from LINEAR_SCAN_THRESHOLD up to MIN_CAPACITY.
inline size_t effective_capacity() {
  size_t cap = LINEAR_SCAN_THRESHOLD;
  while (cap < (size_t)MIN_CAPACITY) cap <<= 1;
  return cap;
}

// AES-128 PRF over one padded block, the same tag derivation the OSAM
// benchmarks use, so both systems pay the same hashing cost per op.
struct AesPrf {
  __m128i rk[11];
  AesPrf() {
    rk[0] = _mm_set_epi64x(0x0123456789abcdefLL, (long long)0xfedcba9876543210ULL);
    auto expand = [](__m128i key, __m128i kgen) {
      kgen = _mm_shuffle_epi32(kgen, _MM_SHUFFLE(3, 3, 3, 3));
      key = _mm_xor_si128(key, _mm_slli_si128(key, 4));
      key = _mm_xor_si128(key, _mm_slli_si128(key, 4));
      key = _mm_xor_si128(key, _mm_slli_si128(key, 4));
      return _mm_xor_si128(key, kgen);
    };
#define H2O2RAM_AES_EXP(i, rcon) \
  rk[i] = expand(rk[i - 1], _mm_aeskeygenassist_si128(rk[i - 1], rcon));
    H2O2RAM_AES_EXP(1, 0x01)
    H2O2RAM_AES_EXP(2, 0x02)
    H2O2RAM_AES_EXP(3, 0x04)
    H2O2RAM_AES_EXP(4, 0x08)
    H2O2RAM_AES_EXP(5, 0x10)
    H2O2RAM_AES_EXP(6, 0x20)
    H2O2RAM_AES_EXP(7, 0x40)
    H2O2RAM_AES_EXP(8, 0x80)
    H2O2RAM_AES_EXP(9, 0x1b)
    H2O2RAM_AES_EXP(10, 0x36)
#undef H2O2RAM_AES_EXP
  }
};
inline const AesPrf& aes_prf() {
  static const AesPrf prf;
  return prf;
}

// Top bit cleared: ObliviousMap<uint64_t> uses the key as the index
// verbatim, and Block::dummy() reads that bit as the dummy flag.
inline uint64_t index_of(const uint8_t* key, size_t key_len) {
  uint8_t block[16] = {0};
  std::memcpy(block, key, key_len <= 16 ? key_len : 16);
  const AesPrf& prf = aes_prf();
  __m128i st = _mm_loadu_si128(reinterpret_cast<const __m128i*>(block));
  st = _mm_xor_si128(st, prf.rk[0]);
  for (int i = 1; i < 10; i++) st = _mm_aesenc_si128(st, prf.rk[i]);
  st = _mm_aesenclast_si128(st, prf.rk[10]);
  uint64_t idx;
  std::memcpy(&idx, &st, sizeof(idx));
  return idx & ~(1ULL << 63);
}

// Real data only if tagged with the index it was looked up under.
// Length check uses unsigned wraparound: 0 underflows to UINT64_MAX.
inline bool slot_live(const Slot& s, uint64_t idx) {
  return (s.index == idx) & (s.key_len - 1 < KEY_MAX);
}

// Compares the full KEY_MAX window, so timing never depends on the slot.
inline bool key_matches(const Slot& s, const uint8_t* key, size_t key_len) {
  uint64_t diff = s.key_len ^ (uint64_t)key_len;
  for (size_t i = 0; i < KEY_MAX; i++) {
    uint8_t want = i < key_len ? key[i] : 0;
    diff |= (uint64_t)(uint8_t)(s.key[i] ^ want);
  }
  return diff == 0;
}

// OpenMP and TBB global parallelism cap.
class ThreadBound {
  unsigned threads;
  int prev;
  std::unique_ptr<tbb::global_control> tbb_ctrl;

 public:
  explicit ThreadBound(unsigned threads_)
      : threads(threads_), prev(omp_get_max_threads()) {
    if (threads) {
      // Cap only. OMP team sizes come from the caller's affinity mask and
      // OMP_THREAD_LIMIT, so H2O2RAM may use fewer threads where it wants.
      tbb_ctrl = std::make_unique<tbb::global_control>(
          tbb::global_control::max_allowed_parallelism, threads);
    }
  }

  ~ThreadBound() = default;
};
}  // namespace h2o2ram_detail

struct h2o2ram_map {
  // Declared first: must outlive the map it scopes.
  tbb::task_arena arena;
  unsigned threads;
  // Lives for the whole map: creating a tbb::global_control takes a global
  // lock and renegotiates worker threads, far too expensive per operation.
  h2o2ram_detail::ThreadBound bound;
  std::unique_ptr<h2o2ram_detail::Map> omap;
  size_t live = 0;
  size_t capacity = h2o2ram_detail::effective_capacity();

  explicit h2o2ram_map(unsigned threads_, size_t capacity_ = 0)
      : arena(threads_ == 0 ? tbb::task_arena::automatic : (int)threads_),
        threads(threads_),
        bound(threads_),
        capacity(capacity_ == 0 ? h2o2ram_detail::effective_capacity() : capacity_) {
    // Inside the arena too: construction and autotuning are the most
    // parallel phase.
    // Always empty init: no upfront oblivious build, the map grows via
    // incremental rebuilds. The ladder is pre-sized for `capacity` blocks
    // because growth triggers off _size, which operator[] RMW never moves.
    arena.execute([&] { omap = std::make_unique<h2o2ram_detail::Map>(0, capacity); });
  }

  // Applies this map's core cap to both runtimes.
  template <typename F>
  int run(F&& f) {
    // No per-op global_control or arena entry: the lifetime member `bound`
    // caps TBB, and OMP is capped via environment. Upstream calls are bare.
    return f();
  }
};

extern "C" {
size_t h2o2ram_key_max(void) { return h2o2ram_detail::KEY_MAX; }
size_t h2o2ram_val_size(void) { return h2o2ram_detail::VAL_SIZE; }
size_t h2o2ram_capacity(void) { return h2o2ram_detail::effective_capacity(); }

h2o2ram_map* h2o2ram_map_new_with_capacity(unsigned threads, size_t capacity) {
  // determine_hash mutates an unsynchronised static cache and the global
  // DepthCounter. Only construction reaches them, so serialise it.
  static std::mutex construction_lock;
  try {
    std::lock_guard<std::mutex> guard(construction_lock);
    auto* map = new h2o2ram_map(threads, capacity);
    return map;
  } catch (...) {
    return nullptr;
  }
}


h2o2ram_map* h2o2ram_map_new(unsigned threads) {
  return h2o2ram_map_new_with_capacity(threads, 0);
}

unsigned h2o2ram_threads(const h2o2ram_map* map) {
  if (map == nullptr) return 0;
  return map->threads ? map->threads : (unsigned)map->arena.max_concurrency();
}

void h2o2ram_map_free(h2o2ram_map* map) { delete map; }

size_t h2o2ram_len(const h2o2ram_map* map) { return map ? map->live : 0; }

int h2o2ram_insert(h2o2ram_map* map, const uint8_t* key, size_t key_len,
                   const uint8_t* val) {
  using namespace h2o2ram_detail;

  if (map == nullptr || key == nullptr || val == nullptr) return H2O2RAM_EINVAL;
  if (key_len == 0 || key_len > KEY_MAX) return H2O2RAM_EINVAL;

  const uint64_t idx = index_of(key, key_len);

  Slot fresh;
  fresh.index = idx;
  fresh.key_len = key_len;
  std::memcpy(fresh.key, key, key_len);
  std::memset(fresh.key + key_len, 0, KEY_MAX - key_len);
  std::memcpy(fresh.val, val, VAL_SIZE);

  return map->run([&] {
    // Read-modify-write, never ObliviousRAM::insert: insert() appends a
    // second block under the same id and a rebuild can then return
    // either. operator[] extracts the existing element first.
    Slot& s = (*map->omap)[idx];

    const bool live = slot_live(s, idx);
    const bool same = live & key_matches(s, key, key_len);
    // Bitwise, not &&, to avoid short circuit branches on slot content.
    const bool room = map->live < map->capacity;
    const bool claim = !live & room;
    // Refused: hand the block back instead of leaking a capacity slot.
    // A live slot is kept even on collision, it is another key's data.
    const bool drop = !live & !room;

    // Branchless, so the trace does not reveal whether the key existed.
    // Scrub first, then claim overwrites it.
    const Slot empty{};
    ORAM::CMOV(!live, s, empty);
    ORAM::CMOV(same | claim, s, fresh);
    ORAM::CMOV(drop, block_id_of(s), DEAD_BLOCK);

    map->live += (size_t)claim;

    // Selected, not branched. In precedence order: same implies live.
    int rc = H2O2RAM_FULL;
    ORAM::CMOV(claim, rc, (int)H2O2RAM_OK);
    ORAM::CMOV(live, rc, (int)H2O2RAM_COLLISION);
    ORAM::CMOV(same, rc, (int)H2O2RAM_OK);
    return rc;
  });
}

int h2o2ram_get(h2o2ram_map* map, const uint8_t* key, size_t key_len,
                uint8_t* val_out) {
  using namespace h2o2ram_detail;

  if (map == nullptr || key == nullptr || val_out == nullptr)
    return H2O2RAM_EINVAL;
  if (key_len == 0 || key_len > KEY_MAX) return H2O2RAM_EINVAL;

  const uint64_t idx = index_of(key, key_len);

  return map->run([&] {
    Slot& s = (*map->omap)[idx];

    const bool live = slot_live(s, idx);
    const bool same = live & key_matches(s, key, key_len);

    Slot out{};
    ORAM::CMOV(same, out, s);
    std::memcpy(val_out, out.val, VAL_SIZE);

    // Scrub the recycled miss block and hand it back, else every key
    // ever missed occupies a capacity slot forever. Live slots stay.
    const Slot empty{};
    ORAM::CMOV(!live, s, empty);
    ORAM::CMOV(!live, block_id_of(s), DEAD_BLOCK);

    int rc = H2O2RAM_NOT_FOUND;
    ORAM::CMOV(same, rc, (int)H2O2RAM_OK);
    return rc;
  });
}
}
