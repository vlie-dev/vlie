//! verdict: javac 25.0.5 reject h=89a47a33b87b8c1c compiler.err.record.cannot.declare.instance.fields@2:34
record Point(int x, int y) { int z; }
//                               ^ J14006 instance-field
