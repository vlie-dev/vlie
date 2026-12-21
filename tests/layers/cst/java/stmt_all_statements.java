class C {
    void m() {
        class Statements {
    void controlFlow() {
        if (x > 0) {
            y = 1;
        } else {
            y = -1;
        }

        for (int i = 0; i < 10; i++) {
            sum += i;
        }

        for (String item : items) {
            process(item);
        }

        while (running) {
            tick();
        }

        do {
            attempt();
        } while (!done);
    }

    void exceptionHandling() {
        try (var conn = getConnection(); var stmt = conn.createStatement()) {
            stmt.execute(sql);
        } catch (IOException | SQLException e) {
            log(e);
        } finally {
            cleanup();
        }
    }

    String switchExpr(int x) {
        return switch (x) {
            case 1 -> "one";
            case 2 -> "two";
            default -> "other";
        };
    }

    void jumps() {
        outer:
        for (int i = 0; i < 10; i++) {
            if (i == 5) break outer;
            if (i == 3) continue;
        }
        assert x > 0 : "positive";
        throw new RuntimeException();
    }
}
    }
}
