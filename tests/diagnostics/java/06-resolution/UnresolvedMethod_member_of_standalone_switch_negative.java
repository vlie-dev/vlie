//! tests: J06005 member-of-standalone-switch
//! expect: none
//! verdict: javac 27.0.1.1 accept h=11a6d786e1c937e0
// A standalone switch expression has its results' least upper bound as its
// type (JLS 15.28.1), so a `var` it initializes has that type's members
// (error-prone's `AssertThrowsMinimizer.needsHoisting`).
import java.util.List;

interface Expr { }

interface Call extends Expr {
    List<? extends Expr> args();
}

interface Ref extends Expr {
    Expr qualifier();
}

class SwitchMembers {
    boolean hoist(Expr tree) {
        var arguments =
            switch (tree) {
                case Call call -> call.args();
                case Ref ref -> List.of(ref.qualifier());
                default -> throw new AssertionError();
            };
        return arguments.stream().noneMatch(a -> hoist(a));
    }
}
