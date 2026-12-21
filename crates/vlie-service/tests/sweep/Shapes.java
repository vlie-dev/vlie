// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package com.ex.core;

import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.function.Function;
import java.util.stream.Collectors;

import com.ex.util.Strings;

/**
 * Shapes and the operations on them. See {@link Shape#area()} and
 * {@link Strings#pad(String, int)}.
 *
 * @author nobody
 */
public final class Shapes {
    /** The unit circle. */
    public static final Shape UNIT = new Circle(1.0);
    private static int created;
    private final List<Shape> shapes = new ArrayList<>();
    private String name = "π shapes 😀";

    public sealed interface Shape permits Circle, Square, Rect {
        double area();

        default String describe() {
            return getClass().getSimpleName() + " of area " + area();
        }
    }

    public record Circle(double radius) implements Shape {
        public Circle {
            if (radius < 0) {
                throw new IllegalArgumentException("negative radius: " + radius);
            }
            created++;
        }

        @Override
        public double area() {
            return Math.PI * radius * radius;
        }
    }

    public record Square(double side) implements Shape {
        @Override
        public double area() {
            return side * side;
        }
    }

    public static final class Rect implements Shape {
        private final double w;
        private final double h;

        public Rect(double w, double h) {
            this.w = w;
            this.h = h;
        }

        @Override
        public double area() {
            return w * h;
        }
    }

    public enum Kind {
        ROUND("round"), FLAT("flat") {
            @Override
            String label() {
                return "FLAT!";
            }
        };

        private final String text;

        Kind(String text) {
            this.text = text;
        }

        String label() {
            return text;
        }
    }

    public Shapes add(Shape shape) {
        shapes.add(shape);
        return this;
    }

    public <T extends Comparable<? super T>> List<T> mapSorted(Function<? super Shape, ? extends T> f) {
        return shapes.stream().map(f).sorted().collect(Collectors.toList());
    }

    public static Kind kindOf(Shape shape) {
        return switch (shape) {
            case Circle c when c.radius() > 10 -> Kind.ROUND;
            case Circle c -> Kind.ROUND;
            case Square s -> Kind.FLAT;
            case Rect r -> Kind.FLAT;
        };
    }

    public double total() {
        double sum = 0;
        for (Shape s : shapes) {
            sum += s.area();
        }
        var text = """
            total: %s
            name: %s
            """.formatted(sum, name);
        Runnable r = () -> System.out.println(text);
        r.run();
        Map<Kind, List<Shape>> byKind = shapes.stream().collect(Collectors.groupingBy(Shapes::kindOf));
        Optional<Shape> first = shapes.stream().findFirst();
        first.ifPresent(x -> System.out.println(x.describe()));
        int count = byKind.size();
        label:
        for (int i = 0; i < count; i++) {
            if (i % 2 == 0) {
                continue label;
            }
        }
        return sum;
    }

    @Deprecated
    public static int created() {
        return created;
    }

    public String padded(int width) {
        return Strings.pad(name, width);
    }

    public static void main(String[] args) {
        Shapes s = new Shapes().add(UNIT).add(new Square(2)).add(new Rect(1, 3));
        System.out.println(s.total());
        System.out.println(s.mapSorted(Shape::area));
        System.out.println(kindOf(UNIT).label());
        new Thread(new Runnable() {
            @Override
            public void run() {
                System.out.println(s.padded(10));
            }
        }).start();
    }
}
