//! tests: J01075 class-in-block-body
//! expect: none
//! verdict: javac 27.0.1.1 accept h=fcc561b34ead611e
class T { void f() { if (true) { class C {} } } }
