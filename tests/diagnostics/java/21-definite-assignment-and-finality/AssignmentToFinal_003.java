//! verdict: javac 25.0.5 reject h=6367d3efa738d42b compiler.err.cant.assign.val.to.var@2:56
class T { int f() { final int y = 3; int z = y; z = 5; y = z; return z; } }
                                                    // ^^^^^ J21006 assign-initialized-final
