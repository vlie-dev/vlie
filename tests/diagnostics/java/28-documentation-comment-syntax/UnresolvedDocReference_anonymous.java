//! tests: J28023 member-of-anonymous-class
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 reject h=12b3c93252031010 compiler.err.dc.ref.not.found@14:20 compiler.err.dc.ref.not.found@14:40 compiler.err.dc.ref.not.found@14:55 compiler.err.dc.ref.not.found@14:68

/** Holds. */
class UnresolvedDocReferenceAnonymous {
    Object o = new Object() {
        void take(int a) {}

        void m() {
            int inner = 0;
        }

        /** {@link #take(long)} {@link #inner} {@link #q()} {@link #a} */
        //~^ J28023 member-of-anonymous-class
        //~^^ J28023 member-of-anonymous-class
        //~^^^ J28023 member-of-anonymous-class
        //~^^^^ J28023 member-of-anonymous-class
        int q;
    };
}
