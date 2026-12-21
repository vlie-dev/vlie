package shapes;

final class Circle implements Shape {
    private final double radius;

    Circle(double radius) {
        this.radius = radius;
    }

    @Override
    public double area() {
        return Math.PI * radius * radius;
    }

    @Override
    public Shape scaled(double factor) {
        return new Circle(radius * factor);
    }
}

final class Square implements Shape {
    static final String UNIT = "m";
    private final double side;

    Square(double side) {
        this.side = side;
    }

    @Override
    public double area() {
        return side * side;
    }

    @Override
    public Shape scaled(double factor) {
        return new Square(side * factor);
    }
}
