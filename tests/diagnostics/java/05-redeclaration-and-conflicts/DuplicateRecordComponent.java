//! tests: J05014 repeated-component
//! verdict: javac 27.0.1.1 reject h=c343dc078fb8e1f8 compiler.err.already.defined(-,kindname.method)@3:14 compiler.err.already.defined(-,kindname.record.component)@3:25
record Point(int x, int x) { }
//                      ^ J05014 repeated-component
//           ^ J05014 second-accessor
