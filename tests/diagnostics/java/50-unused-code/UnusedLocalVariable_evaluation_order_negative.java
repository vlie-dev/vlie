//! tests: J50002 local-read
//! enable: J50002, J50003
//! expect: none
//! verdict: javac 27.0.1.1 accept h=7f6b56a6f37d5e69
// A qualified creation evaluates its outer instance (JLS 15.9.4), and `$iter`
// names the local declared here, not the iterator a for-each loop uses.
class UnusedLocalVariable_evaluation_order_negative {
    class Inner {
    }

    Object qualifiedCreation() {
        UnusedLocalVariable_evaluation_order_negative o =
                new UnusedLocalVariable_evaluation_order_negative();
        return o.new Inner();
    }

    int iteratorName(java.util.List<Integer> xs) {
        int $iter = 5;
        for (int x : xs) {
        }
        return $iter;
    }
}
