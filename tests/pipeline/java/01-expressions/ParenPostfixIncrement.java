class Foo<X> {
    X x;
}

class ParenPostfixIncrement {
    static void test(Foo<Integer> foo) {
        int a = foo.x;
        int b = (foo.x) += 1;
        int c = (foo.x)++;
        int d = ++(foo.x);
        int e = (foo.x)--;
        int f = --(foo.x);
    }
}
