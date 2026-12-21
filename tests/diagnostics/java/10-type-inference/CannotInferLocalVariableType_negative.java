//! tests: J10004 cast-initializer
//! expect: none
//! verdict: javac 25.0.5 accept h=999b0291fc6d871e
class T { void f() { var r = (Runnable) () -> {}; var s = (String) null; } }
