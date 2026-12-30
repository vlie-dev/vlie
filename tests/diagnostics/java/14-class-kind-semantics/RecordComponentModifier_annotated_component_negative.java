//! tests: J14020 annotated-components
//! expect: none
//! verdict: javac 27.0.1.1 accept h=2d8d4b913ab5c0fb
record Point(@Deprecated int x, int... rest) {}
