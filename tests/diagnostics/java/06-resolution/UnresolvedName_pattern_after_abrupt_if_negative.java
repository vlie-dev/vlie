//! tests: J06004 pattern-after-abrupt-if
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e35df1f0e7ed32d8
// JLS 6.3.2.2: `if (e) S` introduces e's when-false bindings into the rest
// of the block when S can't complete normally, and `if (e) S else T`
// introduces the bindings of the branch that can complete normally when the
// other can't (JLS 14.22).
class C {
    int returns(Object o) {
        if (!(o instanceof String s)) return 0;
        return s.length();
    }

    int throwsException(Object o) {
        if (!(o instanceof String s)) throw new RuntimeException();
        return s.length();
    }

    int elseCompletes(Object o) {
        if (!(o instanceof String s)) {
            return 0;
        } else {
            o = null;
        }
        return s.length();
    }

    int thenCompletes(Object o) {
        if (o instanceof String s) {
            o = null;
        } else {
            return 0;
        }
        return s.length();
    }

    int labeled(Object o) {
        L: if (!(o instanceof String s)) {
            return 0;
        }
        return s.length();
    }

    void lambdaBlock(Object o) {
        Runnable r = () -> {
            if (!(o instanceof String s)) return;
            s.length();
        };
    }

    int switchGroup(Object o, int k) {
        switch (k) {
            case 1:
                if (!(o instanceof String s)) return 0;
                return s.length();
            default:
                return 0;
        }
    }
}
