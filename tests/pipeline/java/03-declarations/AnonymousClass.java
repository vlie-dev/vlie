class AnonymousClass {
    Runnable makeRunner(int n) {
        return new Runnable() {
            public void run() {
                System.out.println("count=" + n);
            }
        };
    }
}
