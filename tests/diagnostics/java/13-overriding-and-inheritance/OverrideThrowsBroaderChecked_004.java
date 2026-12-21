//! verdict: javac 25.0.5 reject h=7d0b3bd0dfd3fac7 compiler.err.override.meth.doesnt.throw(compiler.misc.cant.override,-)@2:58
class Base { void m() {} } class Sub extends Base { void m() throws java.io.IOException {} }
                                                 // ^^^^^^ J13006 jdk-checked-exception
