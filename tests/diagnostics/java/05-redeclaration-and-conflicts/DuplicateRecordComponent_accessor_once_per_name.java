//! verdict: javac 27.0.1.1 reject h=eba2194ea76210e1 compiler.err.already.defined(-,kindname.method)@2:10 compiler.err.already.defined(-,kindname.record.component)@2:24 compiler.err.already.defined(-,kindname.record.component)@2:32
record S(int i, String i, long i) {}
//                     ^ J05014 accessor-once-per-name
//                             ^ J05014 accessor-once-per-name
//       ^ J05014 accessor-once-per-name
