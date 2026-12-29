//! verdict: javac 27.0.1.1 reject h=e760df001a25e992 compiler.err.type.var.cant.be.deref@2:26
class C<T> { Object x = T.class; }
                     // ^ J09001 class-literal
