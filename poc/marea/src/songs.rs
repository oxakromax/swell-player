//! Invented songs: nothing here comes from TIDAL, and nothing sounds.

pub struct Song {
    pub title: &'static str,
    pub artists: &'static str,
    pub cover: &'static str,
    pub bytes: &'static [u8],
    pub seconds: f32,
    pub format: &'static str,
    pub lyrics: &'static [&'static str],
}

macro_rules! song {
    ($title:literal, $artists:literal, $cover:literal, $m:literal : $s:literal, $format:literal, $lyrics:expr) => {
        Song {
            title: $title,
            artists: $artists,
            cover: $cover,
            bytes: include_bytes!(concat!("../assets/covers/", $cover, ".png")),
            seconds: $m as f32 * 60.0 + $s as f32,
            format: $format,
            lyrics: &$lyrics,
        }
    };
}

#[allow(clippy::zero_prefixed_literal)] // 4:03 is how a length is written.
pub static SONGS: [Song; 10] = [
    song!("Marea viva", "Nuria Vela", "marea-viva", 3:42, "FLAC 24/96", [
        "Dejé la ropa en la orilla", "y el nombre sobre la sal",
        "Vino la noche a buscarme", "con su manera de hablar",
        "Sube, marea, sube", "que hoy no quiero tocar fondo",
        "Sube, marea, sube", "llévame donde me escondo",
        "Todo lo que pesa flota", "si lo dejas respirar",
        "Sube, marea, sube", "ya no hay nada que salvar"]),
    song!("Hora punta", "Los Trenes de Ayer", "hora-punta", 2:58, "FLAC 24/48", [
        "Suena el andén a las siete", "Nadie se mira al pasar",
        "Llevo el domingo en los pies", "y un lunes por estrenar",
        "Corre, corre", "que se nos va la ciudad", "Corre, corre", "ya habrá tiempo de llegar"]),
    song!("Luz de faro", "Ismael Oca, Coro del Puerto", "luz-de-faro", 4:16, "FLAC 24/96", [
        "Cada doce segundos", "vuelves a pasar por mí",
        "Guardo la sombra del medio", "para acordarme de ti",
        "Luz de faro", "dime si queda lejos", "Luz de faro", "que me estoy haciendo viejo"]),
    song!("Carta a todas las ciudades que vimos desde la carretera (feat. Kaede Mori, Los Trenes de Ayer & Coro del Puerto) [Versión extendida en vivo]",
        "Abril Montes, Kaede Mori, Los Trenes de Ayer, Coro del Puerto, Ismael Oca, Nuria Vela", "carretera", 7:31, "FLAC 24/192", [
        "Querida ciudad sin nombre", "te vimos a contraluz",
        "Tenías una ventana abierta", "y en la ventana una cruz",
        "No paramos, no paramos", "perdona la educación",
        "No paramos, no paramos", "iba sonando esta canción"]),
    song!("波の手紙", "Kaede Mori", "nami", 3:27, "FLAC 24/96", [
        "波が手紙を運ぶ", "まだ乾かない文字で", "君の街の灯りが", "水の上で揺れてる",
        "届かなくていい", "ただ流れていけ", "朝が来るまでは", "ここで待っている"]),
    song!("Flor de sal", "Nuria Vela, Abril Montes", "flor-de-sal", 3:05, "FLAC 24/48", [
        "Se me secó el mar en las manos", "y quedó una flor",
        "Blanca de puro cansancio", "limpia de tanto sol",
        "No la soples", "que es lo único que tengo", "No la soples", "que así es como me sostengo"]),
    song!("Hielo fino", "Vatn", "hielo", 5:12, "FLAC 24/192", [
        "Camina despacio", "que el lago está oyendo", "Abajo hay un cielo", "que sigue lloviendo",
        "Hielo fino", "hielo fino", "no me digas", "cuánto aguanta"]),
    song!("Limón y medio", "Combo Sotavento", "limon", 2:41, "FLAC 16/44.1", [
        "Medio para el agua", "medio para el pan", "y el que nos sobraba", "se lo llevó Juan",
        "Exprime, exprime", "que queda verano", "Exprime, exprime", "y dame la mano"]),
    song!("Bajamar", "Nuria Vela", "marea-viva", 4:03, "FLAC 24/96", [
        "Mira lo que había debajo", "todo este tiempo", "un ancla, un zapato", "y tu juramento"]),
    song!("Último metro", "Los Trenes de Ayer", "hora-punta", 3:19, "FLAC 24/48", [
        "Dos en un vagón vacío", "y sobra la mitad", "Baja donde quieras", "yo voy hasta el final"]),
];

pub const LOUDNESS_POINTS: usize = 200;

/// A made-up loudness curve with an intro, verses, choruses and an ending.
/// The real app would measure it from the audio it already keeps on disk.
pub fn loudness(seed: usize) -> Vec<f32> {
    let mut state = 0x9E37_79B9_u32.wrapping_mul(seed as u32 + 7);
    let mut random = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state as f32 / u32::MAX as f32
    };
    for _ in 0..12 {
        random();
    }
    // Each song has its own number of parts and its own peaks.
    let count = 7 + (random() * 7.0) as usize;
    let every = 2 + (random() * 3.0) as usize;
    let sections: Vec<f32> = (0..count)
        .map(|i| match i {
            0 => 0.1 + random() * 0.4,
            i if i == count - 1 => 0.1 + random() * 0.35,
            i if i % every == every - 1 => 0.74 + random() * 0.26,
            _ => 0.26 + random() * 0.36,
        })
        .collect();
    let raw: Vec<f32> = (0..LOUDNESS_POINTS)
        .map(|i| {
            let at = i as f32 / LOUDNESS_POINTS as f32 * (count as f32 - 0.01);
            sections[at as usize] * (0.62 + random() * 0.5)
        })
        .collect();
    (0..LOUDNESS_POINTS)
        .map(|i| {
            let (from, to) = (i.saturating_sub(2), (i + 3).min(LOUDNESS_POINTS));
            raw[from..to].iter().sum::<f32>() / (to - from) as f32
        })
        .collect()
}
