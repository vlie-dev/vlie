//! verdict: javac 25.0.5 reject h=d198b33553262d1b compiler.err.no.intf.expected.here@2:17 compiler.err.intf.expected.here@2:48
class C extends Runnable {} class D implements Object {}
             // ^^^^^^^^ J14009 jdk-interface-in-extends
                                            // ^^^^^^ J14009 jdk-class-in-implements
