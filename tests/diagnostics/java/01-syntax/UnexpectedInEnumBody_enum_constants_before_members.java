//! tests: J01038 enum-constants-before-members
//! expect: none
//! verdict: javac 25.0.5 accept h=f78e20d89435e608
enum Near { ONE, TWO; void f() {} }
