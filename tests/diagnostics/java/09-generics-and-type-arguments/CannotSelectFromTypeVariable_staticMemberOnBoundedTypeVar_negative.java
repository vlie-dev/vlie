//! tests: J09001 static-member-type-selected-from-bounded-type-var
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6639e5db2f80d12d
interface BaseFilter {
    interface Listener {
        void onDone();
    }
}
class Node<F extends BaseFilter> {
    void run(Object obj) {
        if (obj instanceof F.Listener) {
            F.Listener l = (F.Listener) obj;
            l.onDone();
        }
    }
}
