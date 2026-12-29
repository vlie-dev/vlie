//! verdict: javac 27.0.1.1 reject h=3f420f1cd83a1004 compiler.err.override.meth.doesnt.throw(compiler.misc.cant.override,-)@3:31
class Base { void m() {} }
class Sub extends Base { void m() throws java.lang.Exception {} }
                      // ^^^^^^ J13006 throws-added
