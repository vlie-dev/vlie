class MethodCall {
    int add(int a, int b) { return a + b; }
    int test_no_args() { return add(1, 2); }
    int test_chain() { return add(add(1, 2), 3); }
}
