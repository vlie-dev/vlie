package shapes;

import org.junit.jupiter.api.Test;

/** Checks the figures (see https://example.com/shapes/guide). */
class AppTest {
    // The empty case, from https://example.com/shapes/empty.
    @Test
    void emptyArea() {
        var shapes = new java.util.ArrayList<Shape>();
        double area = shapes.size();
        /* Quoted links are not comments: */
        String quoted = "http://example.org/in-a-string";
        char quote = '"';
        String block = """
            // not a comment, http://example.net/in-a-text-block
            """;
        if (area > 0) {
            System.out.println(quoted + quote + block);
        }
    }

    @Test
    void eachArea() {
        for (var shape : shapes()) {
            System.out.println(shape.area());
        }
    }

    java.util.List<Shape> shapes() {
        Runnable task = new Runnable() {
            @Override
            public void run() {
                shapes();
            }
        };
        task.run();
        return java.util.List.of();
    }
}
