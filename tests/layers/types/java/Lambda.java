import java.util.function.Function;

class Lambda {
    Function<Integer, Integer> increment() {
        return x -> x + 1;
    }

    Function<Integer, Integer> incrementBlock() {
        return (Integer x) -> {
            return x + 1;
        };
    }
}
