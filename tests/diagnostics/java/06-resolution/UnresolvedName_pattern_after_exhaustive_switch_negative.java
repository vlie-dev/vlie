//! tests: J06004 pattern-after-exhaustive-switch
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6feb56d95ff949fe
// JLS 6.3.2, 14.11.2, 14.22: an enhanced switch statement over a sealed
// interface completes normally only through its arms, so an `if` whose abrupt
// branch ends in such a switch introduces its pattern binding into the rest
// of the block.
sealed interface S permits E {}

enum E implements S { A, B }

class C {
    int shadowed;

    void afterIf(S s, Object o) {
        int before = 0;
        before = 1;
        if (!(o instanceof String str)) {
            switch (s) {
                case E.A -> throw new IllegalStateException();
                case E.B -> throw new IllegalArgumentException();
            }
        }
        str.length();
    }

    void afterElse(S s, Object o) {
        if (o instanceof String str) {
            str.length();
        } else {
            switch (s) {
                case E.A -> throw new IllegalStateException();
                case E.B -> throw new IllegalArgumentException();
            }
        }
        str.length();
    }

    void chained(S s1, Object o1, Object o2) {
        if (!(o1 instanceof S s2)) {
            switch (s1) {
                case E.A -> throw new IllegalStateException();
                case E.B -> throw new IllegalArgumentException();
            }
        }
        if (!(o2 instanceof String str)) {
            switch (s2) {
                case E.A -> throw new IllegalStateException();
                case E.B -> throw new IllegalArgumentException();
            }
        }
        str.length();
    }

    void shadowsField(S s, Object o) {
        if (!(o instanceof String shadowed)) {
            switch (s) {
                case E.A -> throw new IllegalStateException();
                case E.B -> throw new IllegalArgumentException();
            }
        }
        shadowed.length();
    }

    void capturedByInnerAndLambda(S s, Object o) {
        if (!(o instanceof String str)) {
            switch (s) {
                case E.A -> throw new IllegalStateException();
                case E.B -> throw new IllegalArgumentException();
            }
        }
        Runnable r1 = () -> str.length();
        Runnable r2 = new Runnable() {
            @Override
            public void run() {
                str.length();
            }
        };
        r1.run();
        r2.run();
    }
}
