# Vendored: asio-sys 0.4.0

Vendored (Apache-2.0, see LICENSE) so Synkopa can open one ASIO driver without starting the
others. CPAL has no way to open a driver by name: its device iterator loads and initialises
every registered driver up to the wanted one. A driver whose hardware is unplugged can hang,
show its own dialog or crash there, which kept people from using a driver that works.

Our only delta is `with_only_driver` in `src/bindings/mod.rs`, marked "VENDORED PATCH": while
it runs, `Asio::driver_names` on that thread returns the named driver alone. The examples
were left out. Drop this copy when CPAL can open an ASIO device by name.
