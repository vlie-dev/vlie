//! verdict: javac 25.0.5 reject h=85ea4f12b3b7054c compiler.err.enum.cant.be.instantiated@2:52
enum Color { RED } class T { void f() { Object o = new Color(); } }
                                                // ^^^^^^^^^^^ J14008 enum
