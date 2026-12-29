//! tests: J23001 finally-caught-by-enclosing-try
//! expect: none
//! verdict: javac 27.0.1.1 accept h=7dac53acc420919f
class FinallyCaughtByEnclosingTry {
    void m() {
        try {
            try {
            } finally {
                throw new Exception();
            }
        } catch (Exception e) {
        }
    }
}
