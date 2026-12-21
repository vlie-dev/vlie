//! tests: J28019 overriding-or-unread-declaration
//! expect: none
//! xlint: -Xdoclint
//! verdict: javac 25.0.5 accept h=d1894ede1e8e8b84
/** Checks. */
class Checks implements Runnable, Comparable<Checks> {
    /** Builds one. */
    public Checks() { }

    public void run() { }

    public int compareTo(Checks other) { return 0; }

    @Override
    public String toString() { return ""; }

    /** Doc. */
    void local() {
        class Local { int field; }
        Runnable r = () -> { };
    }

    /// A Markdown comment.
    void markdown() { }
}
