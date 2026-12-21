//! tests: J07002 annotation-member-class
//! expect: none
//! verdict: javac 25.0.5 accept h=82606a9415ca47a9
@interface Proxy { class Binder { static Object install() { return new Binder(); } } }
