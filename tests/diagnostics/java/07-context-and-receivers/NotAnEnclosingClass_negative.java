//! tests: J07003 enclosing-class
//! expect: none
//! verdict: javac 25.0.5 accept h=ea9eceb07e861765
class Outer { class Inner { Object f() { return Outer.this; } } }
