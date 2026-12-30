//! tests: J02016 abstract-native-or-interface-method-without-body
//! expect: none
//! verdict: javac 27.0.1.1 accept h=06e84ece884c40b2
abstract class Foo { abstract void a(); native void n(); }
interface I { void i(); }
