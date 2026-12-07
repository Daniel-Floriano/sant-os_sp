# Sant OS, Rust version: one small binary, $out/bin/sant_os. Built offline from rust/Cargo.lock.
# Size settings (opt-level z, LTO, panic=abort, stripped) live in rust/Cargo.toml.
{ lib, rustPlatform }:

rustPlatform.buildRustPackage {
  pname = "sant_os";
  version = (lib.importTOML ../rust/Cargo.toml).package.version;
  src = lib.cleanSource ../rust;
  cargoLock.lockFile = ../rust/Cargo.lock;
  doCheck = true;
  meta.mainProgram = "sant_os";
}
