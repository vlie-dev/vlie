//! tests: J08001 rigid-array-arguments
//! verdict: javac 25.0.5 reject h=a8d86383e487dc16 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@11:16
import java.util.List;

class RigidArrayArguments<T> {
    List<T[][]> same(List<T[][]> value) {
        return value;
    }

    List<String[][]> wrong(List<T[][]> value) {
        return value; //~ J08001 rigid-array-arguments
    }
}
