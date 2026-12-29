//! tests: J08001 standalone-switch-of-captured-results
//! verdict: javac 27.0.1.1 reject h=5568f61e11a41385 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@20:28 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@26:29
// A standalone switch expression's type is its results' least upper bound
// (JLS 15.28.1): two `List<? extends Expr>` results, each its own capture,
// and a `List<Expr>` meet at `List<capture of ? extends Expr>`.
import java.util.List;

interface Expr { }

interface Call extends Expr {
    List<? extends Expr> args();
}

class StandaloneSwitch {
    void m(Call call, Expr qualifier, Object tree) {
        var same = switch (tree) {
            case Call c -> c.args();
            default -> call.args();
        };
        Integer sameText = same;
//                         ^ J08001 standalone-switch-of-captured-results
        var mixed = switch (tree) {
            case Call c -> c.args();
            default -> List.of(qualifier);
        };
        Integer mixedText = mixed;
//                          ^ J08001 standalone-switch-of-captured-results
    }
}
