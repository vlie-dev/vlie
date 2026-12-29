//! tests: J14003 constructor-in-nested-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9087b3b2fe6aa9b6
interface I { class C { C() {} } }
