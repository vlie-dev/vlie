import java.util.ArrayList;
import java.util.Comparator;
import java.util.List;
import java.util.function.Function;
import java.util.stream.Collectors;

class Expressions {
    static class Foo {
        Foo bar() { return this; }
        void baz(int p, int q) {}
    }

    int x, y, z, i, j, value, count;
    boolean flag;
    Foo foo;
    int[][] arr;
    List<Integer> list;
    Object obj;
    double d;

    void use(String s) {}

    void prattPrecedence() {
        int a = 1 + 2 * 3;
        boolean b = x > 0 && y < 10 || z == 0;
        int c = flag ? x : y;
        x = y = z = 0;
    }

    void primaryAndPostfix() {
        foo.bar().baz(1, 2);
        arr[i][j] = value;
        count++;
        list.stream().map(String::valueOf).collect(Collectors.toList());
    }

    void lambdas() {
        Runnable r = () -> System.out.println("hi");
        Comparator<String> c = (a, b) -> a.compareTo(b);
        Function<Integer, Integer> f = (Integer x) -> { return x * 2; };
    }

    void newAndCast() {
        Object o = new ArrayList<String>(10);
        int[] arr = new int[]{1, 2, 3};
        String s = (String) obj;
        int x = (int) d;
    }

    void instanceofPatterns() {
        if (obj instanceof String s) {
            use(s);
        }
    }
}
