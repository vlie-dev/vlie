//! tests: J28023 comment-in-body-resolves
//! expect: none
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 accept h=0cce969b67785cde
/** Holds. */
class Negative<C> {
    Object o = new Object() {
        /** {@link ##top} {@link #take(int)} {@link C} {@link #outer} */
        int x;

        /** {@link #x} {@link ##top} */
        class In<T> {
            int q;

            /** {@link #q} {@link #x} {@link #In()} {@link #In} {@link T} {@link #hashCode()} */
            void m() {}
        }

        class Sub extends Base {
            /** {@link #base} {@link #Sub()} {@link Deep} {@link Deep#deep} {@link #outer} */
            int y;
        }

        void take(int a) {}
    };

    int outer;

    static class Base {
        int base;

        static class Deep {
            int deep;
        }
    }
}
