class DeclaratorScopes {
    int later;
    int block() {
        int first = later, later = first;
        return later;
    }
    int loop() {
        for (int first = later, later = first; later < 1;) {
            return first;
        }
        return later;
    }
    int selection(int key) {
        switch (key) {
            case 0:
                int first = later, later = first;
                return later;
            default:
                later = 0;
                return later;
        }
    }
}
