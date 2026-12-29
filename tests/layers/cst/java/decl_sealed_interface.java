// ===== file: com/example/app/Shape.java =====
package com.example.app;

import java.util.List;
import java.util.Map;
import static java.util.Collections.*;

@SuppressWarnings("unchecked")
public sealed interface Shape permits Circle, Rectangle {
    double area();
}

final class Circle implements Shape {
    public double area() { return 3.14; }
}

final class Rectangle implements Shape {
    public double area() { return 1.0; }
}
