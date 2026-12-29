//! verdict: javac 27.0.1.1 reject h=03ce5cdb69f515aa compiler.err.cant.resolve(-,kindname.class)@2:73
class Host { void m() { new Runnable() { public void run() { Object x = Ghost.this; } }; } }
                                                                     // ^^^^^ J07003
