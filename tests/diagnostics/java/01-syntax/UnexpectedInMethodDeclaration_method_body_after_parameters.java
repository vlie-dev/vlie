//! tests: J01048 method-body-after-parameters
//! expect: none
//! verdict: javac 27.0.1.1 accept h=57d7de703ed19de5
class Near { void f() {} <T> Near(T x) {} }
