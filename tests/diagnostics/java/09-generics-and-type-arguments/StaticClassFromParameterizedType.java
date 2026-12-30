//! verdict: javac 27.0.1.1 reject h=7a0a4147d22e9e47 compiler.err.cant.select.static.class.from.param.type@3:24
class Outer<T> { static class S {} }
class C { Outer<String>.S x; }
       // ^^^^^^^^^^^^^^^ J09002 static-member-class
