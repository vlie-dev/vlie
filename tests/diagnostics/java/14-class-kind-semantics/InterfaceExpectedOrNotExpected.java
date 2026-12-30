//! verdict: javac 27.0.1.1 reject h=2d9cf50ee8098e41 compiler.err.intf.expected.here@2:31
class A {} class B implements A {}
                           // ^ J14009 class-in-implements
