class F { void f() { try (var r = open()) { use(r); } } R open() { return new R(); } void use(R r) {} static class R implements AutoCloseable { public void close() {} } }
