class PatternScopeAfterStatement {
    int afterIf(Object o) {
        if (!(o instanceof String s)) return 0;
        return s.length();
    }

    int afterIfElse(Object o) {
        if (o instanceof String s) {
            o = null;
        } else {
            return 0;
        }
        return s.length();
    }

    int afterLabeledLoop(Object o) {
        L: while (!(o instanceof String s)) {
            o = "";
        }
        return s.length();
    }
}
