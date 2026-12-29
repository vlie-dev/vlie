//! verdict: javac 27.0.1.1 reject h=00a240790dc7a1d1 compiler.err.cant.resolve(-,kindname.class)@2:73
class Host { void m() { new Runnable() { public void run() { Object x = Ghost.this; } }; } }
                                                                     // ^^^^^ J06007
