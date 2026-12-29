//! tests: J08001 rigid-array-arguments
//! verdict: javac 27.0.1.1 reject h=536d5938c7adb77c compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@11:16 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@19:16 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@23:16 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@27:16 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@31:16 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@35:16
import java.util.List;

class RigidArrayArguments<T> {
    List<T[][]> same(List<T[][]> value) {
        return value;
    }

    List<String[][]> wrong(List<T[][]> value) {
        return value; //~ J08001 rigid-array-arguments
    }

    List<T[]> sameRank(List<T[]> value) {
        return value;
    }

    List<String[]> wrongElement(List<T[]> value) {
        return value; //~ J08001 rigid-array-arguments
    }

    List<int[]> primitiveElement(List<T[]> value) {
        return value; //~ J08001 rigid-array-arguments
    }

    List<String[][]> wrongRank(List<T[]> value) {
        return value; //~ J08001 rigid-array-arguments
    }

    List<T[][]> wrongRigidRank(List<T[]> value) {
        return value; //~ J08001 rigid-array-arguments
    }

    List<String[]> wrongBareArgument(List<T> value) {
        return value; //~ J08001 rigid-array-arguments
    }
}
