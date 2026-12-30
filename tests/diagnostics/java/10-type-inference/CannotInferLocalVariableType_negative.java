//! tests: J10004 cast-initializer
//! expect: none
//! verdict: javac 27.0.1.1 accept h=999b0291fc6d871e
class T { void f() { var r = (Runnable) () -> {}; var s = (String) null; } }
