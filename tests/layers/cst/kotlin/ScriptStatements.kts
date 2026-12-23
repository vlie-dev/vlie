plugins {
    kotlin("jvm") version "2.4.20"
}

group = "org.example"

tasks.named<Test>("test") {
    useJUnitPlatform()
}

val port: Int = 8080
