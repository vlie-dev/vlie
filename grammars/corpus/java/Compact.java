// A compact source file with an instance main method, final in Java 25
// (JEP 512): no class declaration, and IO in java.lang.

final String greeting = "Hello";

String greet(String name) {
    return greeting + ", " + name + "!";
}

void main() {
    IO.println(greet("Vlie"));
}
