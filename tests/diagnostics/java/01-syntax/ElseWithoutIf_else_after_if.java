//! tests: J01071 else-after-if
//! expect: none
//! verdict: javac 27.0.1.1 accept h=3e87342023c8e7df
class Near { void f(boolean b) { if (b) {} else {} } }
