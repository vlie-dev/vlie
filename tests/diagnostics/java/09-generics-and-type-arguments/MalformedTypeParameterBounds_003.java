//! verdict: javac 27.0.1.1 reject h=55cabb984d47d627 compiler.err.type.var.may.not.be.followed.by.other.bounds@2:29
class C<X> { <Y extends X & Cloneable> void f(Y y) {} }
                     // ^ J09009 method-type-parameter
