//! tests: J01042 switch-body-with-label
//! expect: none
//! verdict: javac 27.0.1.1 accept h=22761682b53a92bc
class Near { void f(int x) { switch (x) { case 1 -> {} default -> {} } } }
