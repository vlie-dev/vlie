//! varies: lower-bound U+0000 escape followed by fifth hex digit
//! tests: J00007 fifth-hex-digit-is-text
//! expect: none
//! verdict: javac 27.0.1.1 accept h=baeaff9b0e671cf8
class A { String s = "\u00000"; }
