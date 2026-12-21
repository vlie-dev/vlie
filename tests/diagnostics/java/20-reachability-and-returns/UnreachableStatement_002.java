//! verdict: javac 25.0.5 reject h=2cc95abd50260eeb compiler.err.unreachable.stmt@2:30
class T { void f() { return; f(); } }
                          // ^^^ J20001 statement-after-return
