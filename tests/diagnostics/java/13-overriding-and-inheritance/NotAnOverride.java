//! verdict: javac 27.0.1.1 reject h=31975c47cd637e81 compiler.err.method.does.not.override.superclass@2:32
class A {} class B extends A { @Override void f() {} }
                            // ^^^^^^^^^ J13012 empty-superclass
