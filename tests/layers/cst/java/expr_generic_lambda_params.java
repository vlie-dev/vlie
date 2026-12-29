class GenericLambdaParams {
    java.util.function.Function<java.util.List<String>, Integer> f1 = (java.util.List<String> list) -> list.size();
    java.util.function.Function<java.util.Map.Entry<Long, String>, String> f2 = (java.util.Map.Entry<Long, String> e) -> e.toString();
    java.util.function.Consumer<String> r1 = (final var x) -> {};
    java.util.function.Consumer<String> r2 = (@Deprecated var x) -> {};
}
