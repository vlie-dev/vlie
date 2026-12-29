//! verdict: javac 27.0.1.1 reject h=c876f5f5937591eb compiler.err.illegal.record.component.name@2:14 compiler.err.already.defined(-,kindname.record.component)@2:28
record H(int hashCode, int hashCode) {}
//       ^ J14011 public-object-method-name
//                         ^ J05014 object-method-name
