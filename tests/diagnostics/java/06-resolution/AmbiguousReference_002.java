//! verdict: javac 25.0.5 reject h=ff8701f9d430363e compiler.err.ref.ambiguous@2:120
interface Left { int val = 1; } interface Right { int val = 2; } class Mid implements Left, Right { int get() { return val * 2; } }
                                                                                                                    // ^^^ J06003 field-from-two-interfaces
