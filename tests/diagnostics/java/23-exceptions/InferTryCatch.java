//! expect: none
//! verdict: javac 27.0.1.1 accept h=74295835c2b79c75
package test;

class MyException extends RuntimeException {
    int code;
    MyException(int code) { this.code = code; }
}

class TryCatch {
    int risky(boolean fail) {
        try {
            if (fail) {
                throw new MyException(42);
            }
            return 1;
        } catch (MyException e) {
            int c = e.code;
            return -1;
        } finally {
            int cleanup = 0;
        }
    }
}
