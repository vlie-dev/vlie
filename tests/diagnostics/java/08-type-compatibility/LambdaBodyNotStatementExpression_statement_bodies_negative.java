//! tests: J08019 statement-expression-bodies
//! expect: none
//! verdict: javac 27.0.1.1 accept h=7d4aa0057c8a1df0
class Tasks {
    int next() {
        return 1;
    }

    int count;

    void run() {
        Runnable call = () -> next();
        Runnable store = () -> count = 2;
        Runnable bump = () -> count++;
        Runnable make = () -> new StringBuilder();
        java.util.function.IntSupplier value = () -> (next());
    }
}
