package org.vlie.corpus;

import java.util.List;
import java.util.Map;
import java.util.function.Function;
import static java.util.stream.Collectors.toMap;

/**
 * Shapes exercises the Java syntax a grammar meets every day: generics,
 * records, sealed interfaces, switch expressions, lambdas and text blocks.
 */
public sealed interface Shapes permits Shapes.Circle, Shapes.Square {

    double area();

    record Circle(double radius) implements Shapes {
        public Circle {
            if (radius < 0) {
                throw new IllegalArgumentException("radius < 0: " + radius);
            }
        }

        @Override
        public double area() {
            return Math.PI * radius * radius;
        }
    }

    record Square(double side) implements Shapes {
        @Override
        public double area() {
            return side * side;
        }
    }

    static String describe(Shapes shape) {
        return switch (shape) {
            case Circle c when c.radius() == 0 -> "a point";
            case Circle c -> "a circle of radius " + c.radius();
            case Square s -> "a square of side " + s.side();
        };
    }

    static <T extends Shapes> Map<String, Double> areas(List<T> shapes, Function<? super T, String> key) {
        return shapes.stream().collect(toMap(key, Shapes::area, (a, b) -> a + b));
    }

    static String report() {
        var text = """
            Shapes:
              circle \t "round"
              square \"""
            """;
        char quote = '\'';
        long big = 1_000_000L;
        int hex = 0xFF_FF;
        float ratio = 1.5e-3f;
        return text + quote + big + hex + ratio;
    }
}
