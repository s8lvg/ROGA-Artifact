// C adapter exposing the C++ ParOMapBinding to Rust.
#include "interface/par_omap_impl.hpp"

extern "C" {
ParOMapBinding* par_omap_binding_new() { return new ParOMapBinding(); }
void par_omap_binding_free(ParOMapBinding* b) { delete b; }
void par_omap_binding_init_empty(ParOMapBinding* b, uint32_t size, uint32_t cores) {
  b->InitEmpty(size, cores);
}
void par_omap_binding_insert_batch(ParOMapBinding* b, uint32_t n, const Key16* keys,
                                   const uint64_t* vals, bool* flags) {
  b->InsertBatch(n, keys, vals, flags);
}
void par_omap_binding_find_batch(ParOMapBinding* b, uint32_t n, const Key16* keys,
                                 uint64_t* vals, bool* flags) {
  b->FindBatch(n, keys, vals, flags);
}
}
