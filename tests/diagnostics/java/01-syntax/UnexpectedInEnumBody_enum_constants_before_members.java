//! tests: J01038 enum-constants-before-members
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f78e20d89435e608
enum Near { ONE, TWO; void f() {} }
