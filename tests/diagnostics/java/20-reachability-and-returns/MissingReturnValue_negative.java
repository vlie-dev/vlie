//! tests: J20004 bare-return-in-void-lambda
//! expect: none
//! verdict: javac 25.0.5 accept h=1f4a9e1cf109b891
class T { int f() { Runnable r = () -> { return; }; return 1; } }
