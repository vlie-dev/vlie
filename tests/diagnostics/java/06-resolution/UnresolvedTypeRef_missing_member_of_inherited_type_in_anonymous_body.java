//! tests: J06007 missing-member-of-inherited-type-in-anonymous-body
//! verdict: javac 27.0.1.1 reject h=f619399d1e585381 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@15:38
// A qualified name headed by a member type an anonymous class inherits
// still names nothing when that type has no such member.
interface Scheduler {
    Cancelable schedule(Runnable job);

    interface Cancelable {}
}

class Use {
    Object m() {
        return new Scheduler() {
            public Cancelable schedule(final Runnable job) {
                return new Cancelable.Missing();
                //~^ J06007 missing-member-of-inherited-type-in-anonymous-body
            }
        };
    }
}
