//! tests: J13010 class-overrides-conflict
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a7c243d5eac5a5e5
interface A { default void m() {} } interface B { default void m() {} } class C implements A, B { public void m() {} }
