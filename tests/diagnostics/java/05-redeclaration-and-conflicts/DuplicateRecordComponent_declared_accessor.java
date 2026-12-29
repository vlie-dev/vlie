//! verdict: javac 27.0.1.1 reject h=1d6d32db8f92fb59 compiler.err.already.defined(-,kindname.record.component)@2:21
record T(int i, int i) { public int i() { return 0; } }
//                  ^ J05014 declared-accessor
