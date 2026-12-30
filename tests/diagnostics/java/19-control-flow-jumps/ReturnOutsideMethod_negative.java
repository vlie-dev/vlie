//! tests: J19006 return-in-lambda-in-initializer
//! expect: none
//! verdict: javac 27.0.1.1 accept h=5c98236b8cd56cf1
class Foo { { Runnable r = () -> { return; }; } }
