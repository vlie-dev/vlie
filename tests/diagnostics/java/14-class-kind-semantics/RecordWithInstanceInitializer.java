//! verdict: javac 27.0.1.1 reject h=390c1fafc2d8dea5 compiler.err.instance.initializer.not.allowed.in.records@2:30
record Point(int x, int y) { { System.out.println("init"); } }
                          // ^ J14005
