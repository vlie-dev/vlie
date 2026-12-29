//! cst: full
class NestedResourceArrayExpressions {
    void run() throws Exception {
        try (AutoCloseable first = open(); AutoCloseable second = open();) {
            for (int i = 0; i < 2; i++) {
                consume(new int[][] {{1, 2}, {3}}, value(i));
            }
        }
        try (AutoCloseable single = open()) {
            consume(new int[][] {{}, {4,},}, value());
        }
    }
}
