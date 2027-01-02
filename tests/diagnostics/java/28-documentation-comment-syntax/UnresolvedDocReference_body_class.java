//! tests: J28023 comment-in-body
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 reject h=7dae622a1e58a91d compiler.err.dc.ref.not.found@9:20 compiler.err.dc.ref.not.found@9:31 compiler.err.dc.ref.not.found@9:41 compiler.err.dc.ref.not.found@16:24 compiler.err.dc.ref.not.found@16:38 compiler.err.dc.ref.not.found@16:54 compiler.err.dc.ref.not.found@23:20 compiler.err.dc.ref.not.found@29:20 compiler.err.dc.ref.not.found@29:30
/** Holds. */
class UnresolvedDocReferenceBodyClass {
    Object o = new Object() {
        int x;

        /** {@link #q} {@link T} {@link #In()} */
        //~^ J28023 comment-in-body
        //~^^ J28023 comment-in-body
        //~^^^ J28023 comment-in-body
        class In<T> {
            int q;

            /** {@link #gone} {@link #x(int)} {@link E} */
            //~^ J28023 comment-in-body
            //~^^ J28023 comment-in-body
            //~^^^ J28023 comment-in-body
            <E> void m() {}
        }

        /** {@link #K} */
        //~^ J28023 comment-in-body
        interface Up {
            int K = 1;
        }

        /** {@link M} {@link #take(long)} */
        //~^ J28023 comment-in-body
        //~^^ J28023 comment-in-body
        <M> void take(int a) {}
    };
}
