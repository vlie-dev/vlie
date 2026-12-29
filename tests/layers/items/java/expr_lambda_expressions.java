class Lambdas {
    void method() {
        Runnable r = () -> {};
        Runnable r2 = () -> System.out.println("hi");
        java.util.function.Function<String, Integer> f = s -> s.length();
        java.util.function.BiFunction<Integer, Integer, Integer> g = (a, b) -> a + b;
        java.util.function.Consumer<String> c = x -> {
            System.out.println(x);
        };
    }
}
