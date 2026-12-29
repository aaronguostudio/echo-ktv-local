# Use a standard Rust installation or a user-local installation without changing login profiles.
if ! command -v cargo >/dev/null && [ -x "$HOME/.local/share/echo-ktv-rs/rust/cargo/bin/cargo" ]; then
  export RUSTUP_HOME="$HOME/.local/share/echo-ktv-rs/rust/rustup"
  export CARGO_HOME="$HOME/.local/share/echo-ktv-rs/rust/cargo"
  export PATH="$CARGO_HOME/bin:$PATH"
fi
