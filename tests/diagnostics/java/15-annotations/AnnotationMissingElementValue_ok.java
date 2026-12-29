//! tests: J15003 every-element-defaulted-or-supplied
//! expect: none
//! verdict: javac 27.0.1.1 accept h=55330abda85e6c83
@interface Tag { String name() default ""; }
@Tag class C {}
@interface Full { int a(); int b(); }
@Full(a = 1, b = 2) class D {}
