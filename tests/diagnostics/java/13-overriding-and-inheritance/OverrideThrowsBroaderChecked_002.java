//! verdict: javac 27.0.1.1 reject h=2f28653145f7cedd compiler.err.override.meth.doesnt.throw(compiler.misc.cant.override,-)@4:31
class Chk extends java.lang.Exception {}
class Base { void run() {} }
class Sub extends Base { void run() throws Chk {} }
                      // ^^^^^^^^ J13006 source-checked-exception
