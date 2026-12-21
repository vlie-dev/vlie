//! verdict: javac 25.0.5 reject h=9496195900f46dc9 compiler.err.illegal.record.component.name@2:25
record Point(int x, int toString) {}
                 // ^^^^^^^^^^^^ J14011 public-object-method-name
