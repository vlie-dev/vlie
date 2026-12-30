//! verdict: kotlinc 2.4.21 accept h=16b07e82200cbd0c
//! language-version: 2.0
//! api-version: 2.0
//! options: -opt-in=probe.ExperimentalApi
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package probe
import java.io.File
@RequiresOptIn
annotation class ExperimentalApi
@ExperimentalApi
interface Generator
fun Generator.createGeneratedFile(codeGenDir: File, fileName: String, sourceFile: File, vararg additionalSourceFiles: File): File = sourceFile
fun Generator.createGeneratedFile(codeGenDir: File, fileName: String, sourceFiles: Set<File>): File = sourceFiles.first()
fun simpleGenerator(action: Generator.(File, List<File>) -> List<File>) {}
fun generate() {
    simpleGenerator { directory, files ->
        val source = files.single()
        listOf(createGeneratedFile(codeGenDir = directory, fileName = source.name, sourceFile = source))
    }
}
@ExperimentalApi
val String.data: String get() = this
fun optedIn(value: String): String = value.data
