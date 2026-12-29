//! tests: J06003 one-field-through-a-diamond
//! expect: none
//! verdict: javac 27.0.1.1 accept h=ea5a1b914318cd9a
interface Base { int k = 1; } interface A extends Base {} interface B extends Base {} class C implements A, B { int f() { return k; } int own; int g() { return own; } }
