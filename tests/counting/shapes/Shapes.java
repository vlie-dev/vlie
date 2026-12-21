package shapes;

public class Shapes {
    public interface Shape {
        int area();
    }

    public static final class Square implements Shape {
        private final int side;

        public Square(int side) {
            this.side = side;
        }

        @Override
        public int area() {
            return side * side;
        }
    }

    public static final class Box<T extends Shape> {
        private final T item;

        public Box(T item) {
            this.item = item;
        }

        public T get() {
            return item;
        }

        public <R> R map(Mapper<? super T, ? extends R> mapper) {
            return mapper.apply(item);
        }
    }

    public interface Mapper<A, B> {
        B apply(A a);
    }

    public static int total(Box<Square> box, int times) {
        int sum = 0;
        for (int i = 0; i < times; i++) {
            if (i % 2 == 0) {
                sum += box.get().area();
            } else {
                sum += box.map(s -> s.area() + 1);
            }
        }
        return sum;
    }

    public static int unreachable() {
        return 1;
        int dead = 2;
    }

    public static int uninitialized(boolean flag) {
        int value;
        if (flag) {
            value = 1;
        }
        return value;
    }
}
