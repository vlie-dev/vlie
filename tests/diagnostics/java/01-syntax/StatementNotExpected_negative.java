//! tests: J01075 class-in-block-body
//! expect: none
//! verdict: javac 25.0.5 accept h=fcc561b34ead611e
class T { void f() { if (true) { class C {} } } }
