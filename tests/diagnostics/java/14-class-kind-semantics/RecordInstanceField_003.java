//! verdict: javac 25.0.5 reject h=16e3a8b840b0baa3 compiler.err.record.cannot.declare.instance.fields@2:32
record Name(String s) { String nickname; }
//                             ^^^^^^^^ J14006 instance-field
