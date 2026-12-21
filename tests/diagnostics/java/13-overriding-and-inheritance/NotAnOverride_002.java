//! verdict: javac 25.0.5 reject h=df846cb3329c0cef compiler.err.method.does.not.override.superclass@2:39
interface I {} class C implements I { @Override void g() {} }
                                   // ^^^^^^^^^ J13012 empty-interface
