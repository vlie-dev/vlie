//! verdict: javac 27.0.1.1 reject h=bdd68a60814aadce compiler.err.implicit.class.does.not.have.main.method@2:1
private void main() {
//~^ J14025 main-of-the-wrong-shape
}

int main(String[] args) {
    return 0;
}

void main(int count) {
}
