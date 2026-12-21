package shapes;

import java.util.ArrayList;
import java.util.List;

public class App {
    private int count;

    public static void main(String[] args) {
        List<Shape> shapes = new ArrayList<>();
        Circle circle = new Circle(2.0);
        shapes.add(circle);
        shapes.add(new Square(3.0));
        double total = circle.area();
        String unit = Square.UNIT;
        shapes.forEach(s -> s.scaled(2.0));
        shapes.stream().map(Shape::area).forEach(System.out::println);
        System.out.println("total " + total + unit);
    }

    private int next() {
        count = count + 1;
        return count;
    }
}
