//! tests: J28022 suppressed-by-doclint-name
//! expect: none
//! options: -Xdoclint:missing
//! verdict: javac 27.0.1.1 accept h=6e56b66b2a4da060

/** Holds. */
@SuppressWarnings("doclint:missing")
interface Negative {
    /** Runs. */
    void run(int x);
}
