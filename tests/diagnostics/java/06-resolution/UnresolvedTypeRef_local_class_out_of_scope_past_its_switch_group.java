//! tests: J06007 local-class-out-of-scope-past-its-switch-group
//! verdict: javac 27.0.1.1 reject h=9dc086f489ce8965 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@21:36 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@28:28
// A local class declared in a switch block statement group is in scope to
// the end of that group (JLS 6.3): a sibling declared in the next group or
// after the switch names no such class, one declared later in the same
// group does.
class Groups {
    void after(int x) {
        switch (x) {
            case 1:
                class Handler {}
                class InGroup {
                    Object build() {
                        return new Handler();
                    }
                }
                break;
            default:
                class NextGroup {
                    Object build() {
                        return new Handler();
//~^ J06007 local-class-out-of-scope-past-its-switch-group
                    }
                }
        }
        class Late {
            Object build() {
                return new Handler();
//~^ J06007 local-class-out-of-scope-past-its-switch-group
            }
        }
    }
}
