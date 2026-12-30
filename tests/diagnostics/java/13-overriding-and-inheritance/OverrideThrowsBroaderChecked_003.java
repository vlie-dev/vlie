//! verdict: javac 27.0.1.1 reject h=187364b2e53bf2cc compiler.err.override.meth.doesnt.throw(compiler.misc.cant.implement,-)@3:41
interface Api { void call(); }
class Impl implements Api { public void call() throws java.io.IOException {} }
                         // ^^^^^^^^^^^^^^^^ J13006 interface-method
