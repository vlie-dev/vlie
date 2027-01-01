// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::{Read as _, Write as _};

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use vlied_transport::pipes::{input, output};

#[tokio::test]
async fn pipes_transfer_binary_data_and_end_at_eof() {
    let (mut output, mut writer) = output().unwrap();
    let payload = [0, 1, 255, 10];
    writer.write_all(&payload).unwrap();
    drop(writer);
    let mut received = Vec::new();
    output.read_to_end(&mut received).await.unwrap();
    assert_eq!(received, payload);

    let (mut input, mut reader) = input().unwrap();
    input.write_all(&payload).await.unwrap();
    input.flush().await.unwrap();
    drop(input);
    received.clear();
    reader.read_to_end(&mut received).unwrap();
    assert_eq!(received, payload);
}
