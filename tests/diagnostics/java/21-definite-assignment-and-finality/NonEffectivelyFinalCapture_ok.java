//! tests: J21007 initialized-local-never-reassigned
//! expect: none
//! verdict: javac 27.0.1.1 accept h=77243149ffbf7a28
interface R { void run(); } class T { void g(int x) {} R f() { int n = 0; R r = () -> g(n); return r; } }
