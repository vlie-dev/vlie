//! varies: upper-bound U+FFFF escape followed by fifth hex digit
//! tests: J00007 fifth-hex-digit-is-text
//! expect: none
//! verdict: javac 27.0.1.1 accept h=344f9cd5c3dbef74
class A { String s = "\uFFFFF"; }
