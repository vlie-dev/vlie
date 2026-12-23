package app;

class Refs {
    int used() {
        return 1;
    }

    int caller() {
        return used() + used();
    }
}
