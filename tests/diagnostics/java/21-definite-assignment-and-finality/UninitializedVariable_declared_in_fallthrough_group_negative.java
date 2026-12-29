//! tests: J21001 declared-in-fallthrough-group
//! expect: none
//! verdict: javac 27.0.1.1 accept h=66e2b6fd5b207d80
// A local declared inside a `case` group that an earlier group falls into
// after running code of its own. Fall-through is modelled by copying the later
// group's statements onto the earlier arm, so the declaration is lowered once
// per arm; a read must bind to its own arm's copy. jackson-databind's
// PropertyBuilder and MappingIterator both have this shape.
class T {
    static boolean flag(int i) { return i > 0; }

    int f(int state, boolean b) {
        int seen = 0;
        switch (state) {
        case 1:
            return 0;
        case 2:
            seen = 1;
            // falls through
        case 3:
        default:
            final int local = state + 1;
            if (flag(local)) {
                return local + seen;
            }
            return seen;
        }
    }
}
