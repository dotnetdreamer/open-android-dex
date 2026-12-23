//! The adapter's packets over a connection: each packet with two bytes of
//! length in front, the way the phone's half sends and takes them
//! (openandroiddex-wmd, NetTap).
//!
//! The phone's USB tethering hands every program's packets to the phone's
//! tap, and the tap passes them to this computer over adb. The engine takes a
//! thing that gives and takes whole packets: this makes one of the connection.

use bytes::Bytes;
use futures::{Sink, SinkExt, Stream, StreamExt};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_util::codec::{Framed, LengthDelimitedCodec};

/// The largest packet either side sends: what two bytes of length can say.
pub const MAX_PACKET: usize = 65535;

/// Whole packets from and to `stream`.
pub fn packets<S>(stream: S) -> impl Stream<Item = std::io::Result<Vec<u8>>> + Sink<Vec<u8>, Error = std::io::Error> + Send + Unpin + 'static
where
    S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
{
    let codec = LengthDelimitedCodec::builder().length_field_length(2).max_frame_length(MAX_PACKET).new_codec();
    Framed::new(stream, codec)
        .map(|packet| packet.map(|bytes| bytes.to_vec()))
        .with(|packet: Vec<u8>| futures::future::ready(Ok::<Bytes, std::io::Error>(Bytes::from(packet))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn a_packet_goes_out_with_its_length_in_front_and_comes_in_whole() {
        let (mut phone, computer) = tokio::io::duplex(4096);
        let mut link = packets(computer);

        link.send(vec![0x45, 1, 2, 3, 4]).await.unwrap();
        let mut sent = [0u8; 7];
        phone.read_exact(&mut sent).await.unwrap();
        assert_eq!(sent, [0, 5, 0x45, 1, 2, 3, 4]);

        // Two packets in one write, the second in two pieces: each comes out whole.
        phone.write_all(&[0, 2, 9, 8, 0, 3, 7]).await.unwrap();
        assert_eq!(link.next().await.unwrap().unwrap(), vec![9, 8]);
        phone.write_all(&[6, 5]).await.unwrap();
        assert_eq!(link.next().await.unwrap().unwrap(), vec![7, 6, 5]);

        // The phone's side closing is the end of the packets.
        drop(phone);
        assert!(link.next().await.is_none());
    }

    #[tokio::test]
    async fn the_largest_packet_passes() {
        let (phone, computer) = tokio::io::duplex(256 * 1024);
        let mut from_computer = packets(computer);
        let mut at_phone = packets(phone);
        let big: Vec<u8> = (0..MAX_PACKET).map(|i| i as u8).collect();
        from_computer.send(big.clone()).await.unwrap();
        assert_eq!(at_phone.next().await.unwrap().unwrap(), big);
    }
}
