//! verdict: javac 27.0.1.1 reject h=f671a6e305051a0c compiler.err.type.var.may.not.be.followed.by.other.bounds@2:36
class C<V, T extends V & Comparable<T>> {}
                  // ^ J09009 class-type-parameter
