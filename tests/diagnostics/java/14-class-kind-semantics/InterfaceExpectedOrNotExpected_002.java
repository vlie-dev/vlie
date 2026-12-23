//! verdict: javac 25.0.5 reject h=4257568e98eaf471 compiler.err.no.intf.expected.here@2:32
interface I {} class C extends I {}
                            // ^ J14030 interface-in-extends
