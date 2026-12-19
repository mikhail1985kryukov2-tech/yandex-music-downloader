// The same waveform is used in the title bar and in Windows Explorer.
pub fn rgba(size: i32) -> Vec<u8> {
    let mut pixels = Vec::new();
    for y in 0..size {
        for x in 0..size {
            let d = ((x as f32 + 0.5) * 64. / size as f32 - 32.).abs();
            let h = ((y as f32 + 0.5) * 64. / size as f32 - 32.).abs();
            let color = if (d - 16.).max(0.).powi(2) + (h - 16.).max(0.).powi(2) > 240. {
                [0, 0, 0, 0]
            } else if [(0., 18.), (9., 12.), (18., 6.)]
                .iter()
                .any(|(i, j)| (d - i).abs() <= 2.6 && h < *j)
            {
                [28, 30, 35, 255]
            } else {
                [255, 209, 46, 255]
            };
            pixels.extend_from_slice(&color);
        }
    }
    pixels
}
