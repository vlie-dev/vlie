//! verdict: javac 27.0.1.1 reject h=7ba5f44d2cfdb2d9 compiler.err.types.incompatible(compiler.misc.incompatible.unrelated.defaults,-)@2:110
interface Left { default int f(int x) { return x; } } interface Right { default int f(int x) { return 0; } } class Both implements Left, Right {}
                                                                                                          // ^^^^^^^^^^ J13010 unrelated-defaults-with-parameters
