//! verdict: javac 27.0.1.1 reject h=6b12c18973759939 compiler.err.expected@5:17 compiler.err.expected@6:24 compiler.err.illegal.start.of.type@6:25 compiler.err.expected@7:28 compiler.err.expected3@7:30 compiler.err.expected@11:21 compiler.err.expected@12:20 compiler.err.illegal.start.of.type@12:21 compiler.err.expected@13:27 compiler.err.expected3@13:29 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@14:20 compiler.err.expected@22:16
// From Java 16 on `record` names no type. A field or a local variable of that
// type is still one, so what follows it is read as itself.
class Records {
    record first; //~ J01087 record-as-a-variable-type
    final record second = null, third = null; //~ J01087 record-as-a-variable-type
    @Deprecated record grid[]; //~ J01087 record-as-a-variable-type
    int count = 0;

    void locals() {
        record plain; //~ J01087 record-as-a-variable-type
        record made = null, other; //~ J01087 record-as-a-variable-type
        final record cells[] = null; //~ J01087 record-as-a-variable-type
        int size = ""; //~ J08001
    }

    record Point(int x) {}
}

enum Kinds {
    ONE;
    record held; //~ J01087 record-as-a-variable-type
}
