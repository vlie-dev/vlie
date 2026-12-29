//! expect: none
//! verdict: javac 27.0.1.1 accept h=d25a913d0e679e2d
sealed interface Expr permits Num, Add {}
record Num(int v) implements Expr {}
record Add(Expr l, Expr r) implements Expr {}
