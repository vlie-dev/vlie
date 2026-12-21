//! verdict: javac 25.0.5 reject h=ddf7cce75d949c33 compiler.err.no.intf.expected.here@2:32
interface I {} class C extends I {}
                            // ^ J14009 interface-in-extends
