//! verdict: javac 25.0.5 reject h=222880891aaea4e2 compiler.err.call.to.super.not.allowed.in.enum.ctor@2:36
enum Color { RED, GREEN; Color() { super(); } }
                                // ^^^^^^^ J24005 explicit-super-call
