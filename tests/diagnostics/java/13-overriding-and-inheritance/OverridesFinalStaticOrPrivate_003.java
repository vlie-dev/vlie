//! verdict: javac 27.0.1.1 reject h=c261752a58665da4 compiler.err.override.meth(compiler.misc.cant.override,-)@2:87
interface I { } class A { final void run() {} } class B extends A implements I { void run() {} }
                                                                                   // ^^^ J13007 subclass-also-implements-interface
