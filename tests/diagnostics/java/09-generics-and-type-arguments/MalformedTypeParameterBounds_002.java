//! verdict: javac 25.0.5 reject h=6445786a661d243e compiler.err.type.var.may.not.be.followed.by.other.bounds@2:26
class C<A, B extends A & Runnable> {}
                  // ^ J09009 class-type-parameter
