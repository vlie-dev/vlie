//! verdict: javac 27.0.1.1 reject h=7e84789719e080aa compiler.err.cant.apply.diamond.1(compiler.misc.diamond.non.generic,-)@2:41
class A { Object f() { return new String<>(); } }
                           // ^^^^^^^^^^^^^^ J10001 jdk-non-generic-class
