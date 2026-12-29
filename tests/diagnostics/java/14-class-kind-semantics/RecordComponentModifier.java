//! verdict: javac 27.0.1.1 reject h=87d0f3def15d5498 compiler.err.record.cant.declare.field.modifiers@2:14 compiler.err.record.cant.declare.field.modifiers@2:27
record Point(final int x, private int y) {}
//           ^ J14020 final-component
//                        ^ J14020 private-component
