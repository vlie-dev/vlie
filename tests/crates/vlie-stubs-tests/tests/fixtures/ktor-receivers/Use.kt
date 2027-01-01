// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// KotlinMetadataCompiler 2.4.20 accepts this consumer at language version
// 2.3 with ktor-receivers.klib and kotlin-stdlib-js.klib on the classpath.
package app

import fixture.ktor.*

fun Application.feature() {}
fun RoutingContext.feature() {}

fun app() {
    embeddedServer(CIO, port = 0) {
        feature()
        routing {
            post("/") {
                call.respondText("ok")
                this@embeddedServer.feature()
            }
        }
    }
}
fun parameters() = Parameters.build { append("a", "b") }
fun Route.extension() { post { call.respondText("ok") } }
fun Route.extension2() { post { feature() } }
fun Application.appModule(x: Int) {}
fun ApplicationTestBuilder.builderFeature() {}
fun t() = testApplication {
    application {
        appModule(1)
        this@testApplication.builderFeature()
    }
}
