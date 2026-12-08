//! Spike antarmuka Leptos (WASM) — **pratinjau baca-saja** di atas JSON API yang sudah ada.
//!
//! Yang dibuktikan spike ini, dan hanya ini:
//!   1. Kontrak `/api/pos` cukup untuk menggerakkan klien WASM tanpa mengubah backend.
//!   2. Cookie sesi yang dibuat halaman SSR (port 3000) tetap dipakai klien WASM yang
//!      dilayani dev server Trunk (port 8080) selama permintaan melewati proxy — satu asal.
//!   3. Biaya sebenarnya bisa diukur (ukuran `.wasm`, waktu build) sebelum diputuskan
//!      menggantikan halaman SSR.
//!
//! Yang **tidak** ada di sini: menulis (approve/koreksi), hidrasi SSR, dan integrasi
//! ke biner `po-app`. Keputusan & pemicunya: `docs/16` §6, catatan pelaksanaan: `docs/17`.

use leptos::*;
use serde::Deserialize;

// ---------------------------------------------------------------- bentuk data API

#[derive(Debug, Clone, Deserialize)]
struct DaftarPo {
    total: i64,
    page: i64,
    per_page: i64,
    items: Vec<RingkasPo>,
}

#[derive(Debug, Clone, Deserialize)]
struct RingkasPo {
    id: i64,
    po_number: String,
    po_date: String,
    supplier_name: Option<String>,
    total_amount: i64,
    status: String,
    priority: String,
    priority_source: Option<String>,
}

// ---------------------------------------------------------------- pengambilan data

/// Ambil satu halaman daftar PO. `None` = semua status.
///
/// Pesan galat sengaja ditulis untuk manusia: 401 hampir selalu berarti "belum login di
/// tab ini", bukan kerusakan server — dan itu penyebab tersering pratinjau tampak kosong.
async fn ambil_daftar(halaman: i64, status: Option<String>) -> Result<DaftarPo, String> {
    let mut url = format!("/api/pos?page={halaman}&per_page=20");
    if let Some(s) = status.as_deref().filter(|s| !s.is_empty()) {
        url.push_str("&status=");
        url.push_str(s);
    }

    let jawaban = gloo_net::http::Request::get(&url)
        .send()
        .await
        .map_err(|e| format!("tidak dapat menghubungi server: {e}"))?;

    let kode = jawaban.status();
    if kode == 401 {
        return Err(
            "Belum masuk. Buka http://localhost:3000/login di tab ini dulu, lalu muat ulang."
                .to_string(),
        );
    }
    if !(200..300).contains(&kode) {
        return Err(format!("server menjawab HTTP {kode}"));
    }

    jawaban
        .json::<DaftarPo>()
        .await
        .map_err(|e| format!("jawaban bukan JSON yang diharapkan: {e}"))
}

// ---------------------------------------------------------------- format tampilan

/// Rupiah dengan pemisah ribuan, dari `i64` — **tidak** lewat `f64` (aturan repo:
/// nominal uang selalu bilangan bulat rupiah agar tidak ada pembulatan biner).
fn rupiah(nilai: i64) -> String {
    let negatif = nilai < 0;
    let mut angka = nilai.unsigned_abs().to_string();
    let mut keluar = String::with_capacity(angka.len() + angka.len() / 3 + 4);
    while angka.len() > 3 {
        let sisa = angka.split_off(angka.len() - 3);
        if !keluar.is_empty() {
            keluar.insert(0, '.');
        }
        keluar.insert_str(0, &sisa);
    }
    if !keluar.is_empty() {
        keluar.insert(0, '.');
    }
    keluar.insert_str(0, &angka);
    format!("Rp {}{}", if negatif { "-" } else { "" }, keluar)
}

fn kelas_status(status: &str) -> &'static str {
    match status {
        "approved" => "badge ok",
        "auto_accepted" => "badge ok",
        "needs_review" => "badge warn",
        "rejected" | "failed" => "badge danger",
        _ => "badge",
    }
}

// ---------------------------------------------------------------- komponen

#[component]
fn Tabel(d: DaftarPo) -> impl IntoView {
    let jumlah = d.items.len();
    let baris = d
        .items
        .into_iter()
        .map(|po| {
            let supplier = po
                .supplier_name
                .clone()
                .unwrap_or_else(|| "—".to_string());
            let prioritas = match po.priority.as_str() {
                "urgent" => match po.priority_source.as_deref() {
                    Some(sumber) => format!("mendesak ({sumber})"),
                    None => "mendesak".to_string(),
                },
                _ => "normal".to_string(),
            };
            view! {
                <tr>
                    <td class="mono">{po.po_number.clone()}</td>
                    <td>{po.po_date.clone()}</td>
                    <td>{supplier}</td>
                    <td class="num">{rupiah(po.total_amount)}</td>
                    <td><span class=kelas_status(&po.status)>{po.status.clone()}</span></td>
                    <td>{prioritas}</td>
                    <td class="mono"><a href=format!("/po/{}", po.id)>"buka (SSR)"</a></td>
                </tr>
            }
        })
        .collect_view();

    if jumlah == 0 {
        view! { <p class="sub">"Tidak ada PO pada filter ini."</p> }.into_view()
    } else {
        view! {
            <table>
                <thead>
                    <tr>
                        <th>"Nomor"</th>
                        <th>"Tanggal"</th>
                        <th>"Supplier"</th>
                        <th class="num">"Total"</th>
                        <th>"Status"</th>
                        <th>"Prioritas"</th>
                        <th></th>
                    </tr>
                </thead>
                <tbody>{baris}</tbody>
            </table>
        }
        .into_view()
    }
}

#[component]
fn App() -> impl IntoView {
    let (halaman, set_halaman) = create_signal(1i64);
    let (status, set_status) = create_signal(String::new());

    // Sumber daya bereaksi terhadap (halaman, status): setiap perubahan memicu satu
    // permintaan baru — inilah beda nyatanya dengan halaman SSR yang butuh muat ulang.
    let daftar = create_resource(
        move || (halaman.get(), status.get()),
        |(h, s)| async move {
            let s = if s.is_empty() { None } else { Some(s) };
            ambil_daftar(h, s).await
        },
    );

    let status_pilihan = ["", "needs_review", "auto_accepted", "approved", "rejected"];

    view! {
        <main>
            <header>
                <h1>"Daftar PO — pratinjau Leptos (WASM)"</h1>
                <p class="sub">
                    "Data diambil dari " <code>"/api/pos"</code>
                    " — kontrak JSON yang sama dengan yang dipakai halaman SSR. "
                    "Tindakan menulis (koreksi, setujui) tetap di halaman SSR."
                </p>
            </header>

            <div class="filter">
                <label for="status">"Status"</label>
                <select
                    id="status"
                    on:change=move |ev| {
                        set_status.set(event_target_value(&ev));
                        set_halaman.set(1);
                    }
                >
                    {status_pilihan
                        .into_iter()
                        .map(|s| {
                            let label = if s.is_empty() { "semua" } else { s };
                            view! { <option value=s>{label}</option> }
                        })
                        .collect_view()}
                </select>

                <button
                    on:click=move |_| set_halaman.update(|p| if *p > 1 { *p -= 1 })
                    disabled=move || halaman.get() <= 1
                >
                    "← sebelumnya"
                </button>
                <span class="sub">{move || format!("halaman {}", halaman.get())}</span>
                <button on:click=move |_| set_halaman.update(|p| *p += 1)>"berikutnya →"</button>
            </div>

            {move || match daftar.get() {
                None => view! { <p class="sub">"Memuat…"</p> }.into_view(),
                Some(Err(pesan)) => view! { <p class="galat">{pesan}</p> }.into_view(),
                Some(Ok(d)) => {
                    let total = d.total;
                    let per_halaman = d.per_page;
                    view! {
                        <p class="sub">
                            {format!("{total} PO · {per_halaman} per halaman")}
                        </p>
                        <Tabel d=d/>
                    }
                    .into_view()
                }
            }}
        </main>
    }
}

fn main() {
    console_error_panic_hook::set_once();
    mount_to_body(App);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rupiah_memakai_pemisah_ribuan_tanpa_f64() {
        assert_eq!(rupiah(0), "Rp 0");
        assert_eq!(rupiah(999), "Rp 999");
        assert_eq!(rupiah(1_000), "Rp 1.000");
        assert_eq!(rupiah(1_500_000), "Rp 1.500.000");
        assert_eq!(rupiah(1_234_567_890), "Rp 1.234.567.890");
        assert_eq!(rupiah(-2_500_000), "Rp -2.500.000");
    }

    #[test]
    fn kelas_status_membedakan_aman_perlu_tinjau_dan_gagal() {
        assert_eq!(kelas_status("approved"), "badge ok");
        assert_eq!(kelas_status("needs_review"), "badge warn");
        assert_eq!(kelas_status("rejected"), "badge danger");
        assert_eq!(kelas_status("draft"), "badge");
    }
}
