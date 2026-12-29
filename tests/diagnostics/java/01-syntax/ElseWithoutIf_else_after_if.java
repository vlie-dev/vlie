//! tests: J01071 else-after-if
//! expect: none
//! verdict: javac 25.0.5 accept h=3e87342023c8e7df
class Near { void f(boolean b) { if (b) {} else {} } }
