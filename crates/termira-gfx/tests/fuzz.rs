//! Light fuzzing: no panic, bounded memory, whatever the input.

use termira_gfx::encode::encode_rgba;
use termira_gfx::sink::RecordingSink;
use termira_gfx::{base64, Geometry, Graphics, Limits};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.next() as u8).collect()
    }
}

fn small() -> (Graphics, RecordingSink) {
    let lim = Limits { max_total_bytes: 1 << 20, max_image_bytes: 1 << 19, max_side: 512, max_payload_bytes: 1 << 20, ..Limits::default() };
    (Graphics::new(lim), RecordingSink::new(Geometry::default()))
}

fn run_all(g: &mut Graphics, s: &mut RecordingSink, data: &[u8]) {
    g.apc_start();
    g.apc_put(data);
    g.apc_end(s);
    g.osc_1337(data, s);
    g.dcs_hook(&[0, 1], &[], 'q');
    data.iter().for_each(|&b| g.dcs_put(b));
    g.dcs_unhook(s);
}

#[test]
fn octets_aleatoires() {
    let (mut g, mut s) = small();
    let mut r = Rng(0xDEADBEEF12345);
    for i in 0..2000 {
        let n = (r.next() % 300) as usize;
        let d = r.bytes(n);
        run_all(&mut g, &mut s, &d);
        assert!(g.core.store.total_bytes() <= 1 << 20, "quota exceeded at iteration {i}");
    }
}

#[test]
fn sequences_kitty_mutees() {
    let (mut g, mut s) = small();
    let png = base64::encode(&encode_rgba(16, 16, &[7; 16 * 16 * 4]));
    let seeds = [
        format!("Ga=T,f=100,i=1,c=3;{png}"),
        "Ga=p,i=1,p=2,P=1,Q=1,H=-3,V=9999999999".to_string(),
        "Ga=d,d=A,x=1,y=1,z=-2147483648".to_string(),
        "Ga=f,i=1,r=2,c=1,x=99999,s=3,v=3;AAAA".to_string(),
        "Ga=a,i=1,s=3,v=2,c=5,r=7,z=-4".to_string(),
        "Ga=c,i=1,r=1,c=2,w=99999".to_string(),
        "Gi=2,s=100000,v=100000,f=24;AAAA".to_string(),
        "Gi=3,f=100,m=1;AAAA".to_string(),
        "Gm=0;".to_string(),
    ];
    let mut r = Rng(99);
    for _ in 0..4000 {
        let mut d = seeds[r.next() as usize % seeds.len()].clone().into_bytes();
        for _ in 0..1 + r.next() % 5 {
            let i = r.next() as usize % d.len();
            match r.next() % 3 {
                0 => d[i] = r.next() as u8,
                1 => d.insert(i, b",=;"[r.next() as usize % 3]),
                _ => {
                    d.remove(i);
                    if d.is_empty() {
                        d.push(b'G');
                    }
                }
            }
        }
        g.apc_start();
        g.apc_put(&d);
        g.apc_end(&mut s);
        g.tick(r.next() % 100_000);
        assert!(g.core.store.total_bytes() <= 1 << 20);
    }
}

#[test]
fn charge_utile_geante_tronquee() {
    let (mut g, mut s) = small();
    g.apc_start();
    g.apc_put(b"Gi=1,s=10,v=10;");
    for _ in 0..64 {
        g.apc_put(&vec![b'A'; 1 << 20]);
    }
    g.apc_end(&mut s);
    assert!(s.last_reply().contains("ENOMEM"));
    assert!(g.core.store.is_empty());
    // Giant Sixel: bounded by max_side / max_image_bytes
    g.dcs_hook(&[], &[], 'q');
    for _ in 0..2000 {
        "!1000~-".bytes().for_each(|b| g.dcs_put(b));
    }
    g.dcs_unhook(&mut s);
    assert!(g.core.store.total_bytes() <= 1 << 20);
}

#[test]
fn bombe_zlib_kitty() {
    let mut g = Graphics::new(Limits { max_payload_bytes: 16 << 20, ..Limits::default() });
    let mut s = RecordingSink::new(Geometry::default());
    // 4 MiB of zeros compressed “stored”: exceeds the announced size (1x1 RGBA)
    let z = base64::encode(&termira_gfx::encode::zlib_stored(&vec![0u8; 4 << 20]));
    g.apc_start();
    g.apc_put(format!("Gi=1,s=1,v=1,o=z;{z}").as_bytes());
    g.apc_end(&mut s);
    assert!(s.last_reply().contains("decompression failed"), "{}", s.last_reply());
}
