class T { void f(Object o) { switch (o) { case Point(int x, int y) -> use(x, y); default -> {} } } record Point(int x, int y) {} void use(int x, int y) {} }
