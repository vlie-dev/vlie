//! verdict: javac 27.0.1.1 reject h=85ea4f12b3b7054c compiler.err.enum.cant.be.instantiated@2:52
enum Color { RED } class T { void f() { Object o = new Color(); } }
                                                // ^^^^^^^^^^^ J14008 enum
