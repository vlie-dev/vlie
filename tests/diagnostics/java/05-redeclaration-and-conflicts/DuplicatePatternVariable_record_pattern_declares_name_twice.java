//! tests: J05011 record-pattern-declares-name-twice
//! verdict: javac 27.0.1.1 reject h=058df084c2564eb7 compiler.err.match.binding.exists@9:48 compiler.err.match.binding.exists@14:61 compiler.err.match.binding.exists@20:37
// JLS 14.30.1: a record pattern may not declare two pattern variables of one
// name, at any depth of nesting, in `instanceof` or in a case label.
class C {
    record R(Object a, Object b) {}

    boolean flat(Object o) {
        return o instanceof R(String s, String s);
//~^ J05011 record-pattern-declares-name-twice
    }

    boolean nested(Object o) {
        return o instanceof R(R(String s, Object a), String s);
//~^ J05011 record-pattern-declares-name-twice
    }

    int caseLabel(Object o) {
        return switch (o) {
            case R(String s, String s) -> 1;
//~^ J05011 record-pattern-declares-name-twice
            default -> 0;
        };
    }
}
