//! verdict: javac 27.0.1.1 reject h=7f05bbfe5ce26827 compiler.err.no.intf.expected.here@2:17 compiler.err.intf.expected.here@2:48
class C extends Runnable {} class D implements Object {}
             // ^^^^^^^^ J14030 jdk-interface-in-extends
                                            // ^^^^^^ J14009 jdk-class-in-implements
