//! tests: J01035 annotation-element-pair
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e04c62dbd79fc1ea
@interface Label { int value(); } @Label(value = 1) class Near {}
