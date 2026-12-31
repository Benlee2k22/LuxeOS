# The library `acpi` in Luxe OS

This is version 7.0.0-pre2 of <https://github.com/rust-osdev/acpi> by Isaac Woods and
contributors, under the MIT or the Apache 2.0 licence. The published version only builds with
an unfinished feature of the Rust compiler, and it cannot talk to the embedded controller of a
laptop. These are all changes:

1. `src/lib.rs`: does not ask for the feature `allocator_ext`.
2. `src/platform/numa.rs` and `src/platform/pci.rs`: fill a list without `to_vec_in`, the only
   use of that feature.
3. `src/aml/mod.rs`: `do_native_region_read` and `do_native_region_write` call the handler that
   was installed for a kind of region. Before, they returned an error. The handler gets a region
   that starts at the place that is meant.
4. `Cargo.toml` is shorter: no tests, which need tools that are not part of the published version.

Go back to the published version as soon as it has the first three.
