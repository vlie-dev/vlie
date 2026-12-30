//! verdict: javac 27.0.1.1 reject h=4257568e98eaf471 compiler.err.no.intf.expected.here@2:32
interface I {} class C extends I {}
                            // ^ J14030 interface-in-extends
