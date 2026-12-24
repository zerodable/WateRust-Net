/// Kamus & Penerjemah Error / Warning EPANET 2.2 / 2.3 ke Bahasa Indonesia yang mudah dipahami.

#[derive(Clone, Debug)]
pub struct GlossaryEntry {
    pub code: &'static str,
    pub category: &'static str,
    pub original: &'static str,
    pub explanation: &'static str,
    pub suggestion: &'static str,
}

#[derive(Clone, Debug)]
pub struct TranslatedMessage {
    pub raw: String,
    pub code: Option<String>,
    pub title: String,
    pub explanation: String,
    pub suggestion: String,
}

pub fn glossary_entries() -> &'static [GlossaryEntry] {
    &[
        // --- Warning Hidraulis (1..=6) ---
        GlossaryEntry {
            code: "WARNING 1",
            category: "Warning Hidraulis",
            original: "System hydraulically unbalanced",
            explanation: "Persamaan hidraulis tidak mencapai keseimbangan (konvergensi) pada jam tersebut.",
            suggestion: "Periksa status valve/pompa yang saling bertabrakan, pipa buntu, atau naikkan batas iterasi (Trials) di Options.",
        },
        GlossaryEntry {
            code: "WARNING 2",
            category: "Warning Hidraulis",
            original: "System may be hydraulically unstable",
            explanation: "Kondisi jaringan berosilasi atau hampir tidak stabil (misalnya valve/pompa buka-tutup berulang).",
            suggestion: "Cek kurva pompa, setting PRV/PSV yang terlalu berdekatan, atau perkecil hydraulic timestep.",
        },
        GlossaryEntry {
            code: "WARNING 3",
            category: "Warning Hidraulis",
            original: "System disconnected",
            explanation: "Ada satu atau lebih node/pipa yang terputus dari sumber air (Reservoir/Tank) akibat pipa/valve tertutup.",
            suggestion: "Buka Network Review untuk melihat node terisolasi, lalu cek status Closed pada pipa/valve/pompa.",
        },
        GlossaryEntry {
            code: "WARNING 4",
            category: "Warning Hidraulis",
            original: "Pumps cannot deliver enough flow or head",
            explanation: "Pompa tidak mampu mencapai head atau debit yang dibutuhkan sistem (bekerja di luar kurva pompa).",
            suggestion: "Periksa kurva Head-Flow pompa, elevasi reservoir/node tujuan, atau tambahkan pompa paralel/seri.",
        },
        GlossaryEntry {
            code: "WARNING 5",
            category: "Warning Hidraulis",
            original: "Valves cannot deliver enough flow or pressure",
            explanation: "Valve (PRV/PSV/FCV) tidak bisa mempertahankan setting tekanannya/debitnya karena suplai kurang atau arah aliran terbalik.",
            suggestion: "Cek arah Node Awal -> Node Akhir valve dan pastikan setting tekanan/debit realistis.",
        },
        GlossaryEntry {
            code: "WARNING 6",
            category: "Warning Hidraulis",
            original: "Negative pressures exist",
            explanation: "Terdapat tekanan negatif (< 0) pada satu atau lebih junction, artinya suplai tidak cukup atau elevasi terlalu tinggi.",
            suggestion: "Aktifkan mode PDA, perbesar diameter pipa utama, naikkan head sumber/pompa, atau cek elevasi node.",
        },
        // --- System / Solver Errors (101..120) ---
        GlossaryEntry {
            code: "ERROR 101",
            category: "Sistem",
            original: "Insufficient memory available",
            explanation: "Memori RAM tidak mencukupi untuk menjalankan simulasi jaringan ini.",
            suggestion: "Kurangi jumlah timestep atau tutup aplikasi berat lain.",
        },
        GlossaryEntry {
            code: "ERROR 102",
            category: "Sistem",
            original: "No network data available",
            explanation: "Tidak ada data jaringan yang termuat di solver.",
            suggestion: "Pastikan model memiliki minimal 1 sumber (Reservoir/Tank), node, dan pipa aktif.",
        },
        GlossaryEntry {
            code: "ERROR 103",
            category: "Sistem",
            original: "Hydraulic solver not initialized",
            explanation: "Solver hidraulis belum diinisialisasi sebelum dijalankan.",
            suggestion: "Jalankan ulang simulasi (Shift+Enter).",
        },
        GlossaryEntry {
            code: "ERROR 104",
            category: "Sistem",
            original: "No hydraulics for water quality analysis",
            explanation: "Analisis kualitas air membutuhkan hasil simulasi hidraulis terlebih dahulu.",
            suggestion: "Pastikan simulasi hidraulis berhasil sebelum menjalankan analisis kualitas air.",
        },
        GlossaryEntry {
            code: "ERROR 106",
            category: "Laporan",
            original: "No results saved to report on",
            explanation: "Belum ada hasil simulasi yang tersimpan ke file output biner untuk ditulis ke laporan (.rpt).",
            suggestion: "Jalankan ulang simulasi penuh; pastikan simulasi hidraulis selesai tanpa error fatal.",
        },
        GlossaryEntry {
            code: "ERROR 110",
            category: "Hidraulis",
            original: "Cannot solve hydraulic equations",
            explanation: "Matriks persamaan hidraulis singular (tidak dapat diselesaikan), biasanya karena jaringan terisolasi total atau komponen terkunci.",
            suggestion: "Cek apakah semua sub-jaringan terhubung ke Reservoir/Tank dan tidak ada dua PRV seri tanpa junction/demand.",
        },
        GlossaryEntry {
            code: "ERROR 120",
            category: "Sistem",
            original: "Cannot solve water quality equations",
            explanation: "Persamaan kualitas air gagal diselesaikan.",
            suggestion: "Periksa nilai reaksi bulk/wall dan kualitas awal node.",
        },
        // --- Input / Topology Errors (200..263) ---
        GlossaryEntry {
            code: "ERROR 200",
            category: "Input / Data",
            original: "One or more errors in input file",
            explanation: "Terdapat satu atau lebih kesalahan format atau nilai pada file jaringan (.inp).",
            suggestion: "Buka View Report (.rpt) dan cek detail baris Error 201–263 di atas pesan ini.",
        },
        GlossaryEntry {
            code: "ERROR 201",
            category: "Input / Data",
            original: "Syntax error in input line",
            explanation: "Format baris tidak dikenali oleh EPANET (kolom kurang, teks salah tempat, atau karakter ilegal).",
            suggestion: "Periksa nama ID (tanpa spasi/titik koma) dan aturan Controls/Rules.",
        },
        GlossaryEntry {
            code: "ERROR 202",
            category: "Input / Data",
            original: "Illegal numeric value",
            explanation: "Ada angka yang tidak valid (teks di kolom angka, negatif pada parameter positif, atau NaN).",
            suggestion: "Periksa elevasi, diameter, panjang, roughness, dan setting valve/pompa.",
        },
        GlossaryEntry {
            code: "ERROR 203",
            category: "Topologi",
            original: "Undefined node referenced",
            explanation: "Ada pipa, pompa, valve, atau kontrol yang merujuk ke ID node yang tidak ada.",
            suggestion: "Periksa Start Node dan End Node pada link terkait atau jalankan Network Review.",
        },
        GlossaryEntry {
            code: "ERROR 204",
            category: "Topologi",
            original: "Undefined link referenced",
            explanation: "Ada kontrol, rule, atau status yang merujuk ke ID link yang tidak ada.",
            suggestion: "Periksa seksi Controls / Rules di Operational Data.",
        },
        GlossaryEntry {
            code: "ERROR 205",
            category: "Input / Data",
            original: "Undefined time pattern referenced",
            explanation: "Ada node/reservoir yang memakai ID Demand/Head Pattern yang belum dibuat.",
            suggestion: "Buat pattern tersebut di Operational Data -> Patterns, atau ubah ke 'No Pattern'.",
        },
        GlossaryEntry {
            code: "ERROR 206",
            category: "Input / Data",
            original: "Undefined curve referenced",
            explanation: "Ada pompa, GPV, atau tangki yang merujuk ke ID Curve yang belum dibuat.",
            suggestion: "Buat kurva tersebut di Operational Data -> Curves dan pasangkan ulang.",
        },
        GlossaryEntry {
            code: "ERROR 207",
            category: "Topologi",
            original: "Attempt made to control a CV",
            explanation: "Pipa Check Valve (CV) tidak boleh dikendalikan oleh Controls/Rules.",
            suggestion: "Hapus kontrol yang menargetkan pipa berstatus CV.",
        },
        GlossaryEntry {
            code: "ERROR 211",
            category: "Input / Data",
            original: "Illegal option or parameter value",
            explanation: "Nilai parameter hidraulis di luar rentang yang diizinkan (mis. diameter <= 0, roughness <= 0, panjang <= 0).",
            suggestion: "Buka Data Tables atau Network Review -> Attribute untuk memperbaiki nilai 0/negatif.",
        },
        GlossaryEntry {
            code: "ERROR 215",
            category: "Input / Data",
            original: "Duplicate ID label",
            explanation: "Terdapat dua node atau dua link dengan ID yang sama persis.",
            suggestion: "Ganti salah satu ID agar semua node unik dan semua link unik.",
        },
        GlossaryEntry {
            code: "ERROR 216",
            category: "Input / Data",
            original: "Energy data refers to undefined pump",
            explanation: "Data energi merujuk ke ID pompa yang tidak ada.",
            suggestion: "Periksa ID pompa pada seksi Energy.",
        },
        GlossaryEntry {
            code: "ERROR 219",
            category: "Topologi",
            original: "Illegal valve connection",
            explanation: "Koneksi valve ilegal: PRV/PSV tidak boleh terhubung langsung ke Reservoir/Tank atau seri langsung dengan PRV/PSV lain.",
            suggestion: "Sisipkan pipa pendek + junction di antara valve dan Reservoir/Tank atau di antara dua PRV.",
        },
        GlossaryEntry {
            code: "ERROR 220",
            category: "Topologi",
            original: "Illegal valve connection to another valve",
            explanation: "Dua valve yang saling memengaruhi terhubung langsung pada node yang sama.",
            suggestion: "Pisahkan kedua valve dengan sebuah pipa dan junction perantara.",
        },
        GlossaryEntry {
            code: "ERROR 223",
            category: "Topologi",
            original: "Not enough nodes in network",
            explanation: "Jumlah node terlalu sedikit (minimal 2 node untuk membentuk jaringan).",
            suggestion: "Tambahkan Reservoir/Tank dan Junction yang dihubungkan pipa.",
        },
        GlossaryEntry {
            code: "ERROR 224",
            category: "Topologi",
            original: "No tanks or reservoirs in network",
            explanation: "Jaringan tidak memiliki sumber air aktif (Reservoir atau Tank).",
            suggestion: "Tambahkan minimal 1 Reservoir atau Tank aktif dan hubungkan ke jaringan.",
        },
        GlossaryEntry {
            code: "ERROR 225",
            category: "Input / Data",
            original: "Invalid lower/upper levels for tank",
            explanation: "Level awal tangki berada di luar rentang Min Level .. Max Level.",
            suggestion: "Pastikan Min Level <= Init Level <= Max Level pada properti Tank.",
        },
        GlossaryEntry {
            code: "ERROR 226",
            category: "Input / Data",
            original: "No head curve or power supplied for pump",
            explanation: "Pompa belum memiliki Pump Curve (HEAD) maupun daya konstan (POWER).",
            suggestion: "Pilih Pump Curve pada properti pompa atau isi POWER <nilai>.",
        },
        GlossaryEntry {
            code: "ERROR 227",
            category: "Input / Data",
            original: "Invalid head curve for pump",
            explanation: "Kurva pompa tidak valid: Head harus menurun saat Flow meningkat (monoton turun).",
            suggestion: "Edit Pump Curve di Operational Data -> Curves agar nilai Head semakin kecil saat Flow naik.",
        },
        GlossaryEntry {
            code: "ERROR 230",
            category: "Input / Data",
            original: "Invalid curve data (non-increasing X values)",
            explanation: "Nilai sumbu X pada kurva harus selalu meningkat dari baris ke baris.",
            suggestion: "Urutkan titik kurva berdasarkan nilai X (Flow/Level) dari kecil ke besar.",
        },
        GlossaryEntry {
            code: "ERROR 233",
            category: "Topologi",
            original: "Unconnected node",
            explanation: "Terdapat node aktif yang tidak terhubung ke pipa/link mana pun.",
            suggestion: "Sambungkan node dengan pipa, nonaktifkan (Shift+A), atau hapus via Network Review.",
        },
        // --- File I/O Errors (301..309) ---
        GlossaryEntry {
            code: "ERROR 301",
            category: "File I/O",
            original: "Identical file names",
            explanation: "Nama file input, report, dan output tidak boleh sama.",
            suggestion: "Jalankan ulang simulasi.",
        },
        GlossaryEntry {
            code: "ERROR 302",
            category: "File I/O",
            original: "Cannot open input file",
            explanation: "Solver tidak dapat membuka file sementara .inp.",
            suggestion: "Periksa izin folder temp Windows atau antivirus yang memblokir file sementara.",
        },
        GlossaryEntry {
            code: "ERROR 303",
            category: "File I/O",
            original: "Cannot open report file",
            explanation: "Solver gagal membuat file laporan .rpt.",
            suggestion: "Periksa ruang disk dan izin tulis di folder temp.",
        },
        GlossaryEntry {
            code: "ERROR 304",
            category: "File I/O",
            original: "Cannot open binary output file",
            explanation: "Solver gagal membuat file output biner .out.",
            suggestion: "Periksa ruang disk dan izin tulis di folder temp.",
        },
    ]
}

/// Terjemahkan satu baris error / warning EPANET mentah menjadi penjelasan bahasa Indonesia.
pub fn translate_epanet_message(raw: &str) -> TranslatedMessage {
    let trimmed = raw.trim();
    let lower = trimmed.to_lowercase();

    // 1. Cek kecocokan kode numerik eksplisit ("Error 219", "EPANET 106", "WARNING 6")
    for entry in glossary_entries() {
        let code_l = entry.code.to_lowercase();
        let num_only = entry.code.split_whitespace().last().unwrap_or("");
        let matches_num = if entry.code.starts_with("ERROR ") {
            lower.contains(&code_l)
                || lower.contains(&format!("epanet {num_only}"))
                || lower.contains(&format!("error {num_only}:"))
        } else {
            lower.contains(&code_l)
        };
        if matches_num {
            return TranslatedMessage {
                raw: trimmed.to_string(),
                code: Some(entry.code.to_string()),
                title: format!("{} — {}", entry.code, entry.category),
                explanation: entry.explanation.to_string(),
                suggestion: entry.suggestion.to_string(),
            };
        }
    }

    // 2. Cek pola teks laporan EPANET (.rpt) yang sering muncul tanpa kode angka
    if lower.contains("negative pressure") {
        return TranslatedMessage {
            raw: trimmed.to_string(),
            code: Some("WARNING 6".into()),
            title: "Tekanan Negatif Terdeteksi".into(),
            explanation: "Satu atau lebih junction memiliki tekanan di bawah 0 (vakum/kekurangan head).".into(),
            suggestion: "Cek elevasi node, perbesar diameter pipa suplai, naikkan head pompa/reservoir, atau aktifkan PDA.".into(),
        };
    }
    if lower.contains("unbalanced") {
        return TranslatedMessage {
            raw: trimmed.to_string(),
            code: Some("WARNING 1".into()),
            title: "Sistem Hidraulis Tidak Seimbang".into(),
            explanation: "Iterasi solver belum konvergen pada jam tersebut sehingga akurasi hasil bisa berkurang.".into(),
            suggestion: "Cek valve/pompa yang saling berlawanan, pipa buntu, atau perbaiki parameter Trials/Accuracy.".into(),
        };
    }
    if lower.contains("disconnected") {
        return TranslatedMessage {
            raw: trimmed.to_string(),
            code: Some("WARNING 3".into()),
            title: "Sebagian Jaringan Terputus dari Sumber".into(),
            explanation: "Ada node yang kehilangan jalur aliran ke Reservoir/Tank karena pipa/valve/pompa tertutup.".into(),
            suggestion: "Buka Network Review untuk melacak node terisolasi dan cek status Closed pada link penghubung.".into(),
        };
    }
    if lower.contains("pump") && (lower.contains("cannot deliver") || lower.contains("closed because")) {
        return TranslatedMessage {
            raw: trimmed.to_string(),
            code: Some("WARNING 4".into()),
            title: "Pompa Tidak Mampu Memenuhi Head / Debit".into(),
            explanation: "Titik kerja pompa melewati batas kurva pompa (shutoff head terlampaui atau debit terlalu besar).".into(),
            suggestion: "Periksa kurva Head-Flow pompa di Operational Data -> Curves atau cek arah pompa.".into(),
        };
    }
    if lower.contains("valve") && lower.contains("cannot deliver") {
        return TranslatedMessage {
            raw: trimmed.to_string(),
            code: Some("WARNING 5".into()),
            title: "Valve Tidak Mampu Mencapai Setting".into(),
            explanation: "Valve tidak bisa menahan tekanan/debit sesuai setting (suplai hulu lebih rendah dari setting atau aliran berbalik).".into(),
            suggestion: "Periksa arah Start -> End node valve dan pastikan nilai Setting realistis.".into(),
        };
    }
    if lower.contains("no results saved") {
        return TranslatedMessage {
            raw: trimmed.to_string(),
            code: Some("ERROR 106".into()),
            title: "Hasil Laporan Belum Tersimpan".into(),
            explanation: "File output biner EPANET belum menyimpan hasil untuk ditulis ke laporan .rpt.".into(),
            suggestion: "Jalankan ulang simulasi (Shift+Enter).".into(),
        };
    }
    if lower.contains("batas maksimum") || lower.contains("truncated") {
        return TranslatedMessage {
            raw: trimmed.to_string(),
            code: Some("TRUNCATED".into()),
            title: "Simulasi Terpotong di Batas Langkah".into(),
            explanation: "Jumlah langkah simulasi melampaui batas aman memori sehingga simulasi dihentikan lebih awal.".into(),
            suggestion: "Perbesar Hydraulic Timestep atau kurangi Duration di Operational Data -> Options.".into(),
        };
    }
    if lower.contains("tank") && (lower.contains("empty") || lower.contains("full") || lower.contains("closed")) {
        return TranslatedMessage {
            raw: trimmed.to_string(),
            code: None,
            title: "Batas Level Tangki Tercapai".into(),
            explanation: "Tangki mencapai level minimum (kosong) atau maksimum (penuh) sehingga saluran masuk/keluarnya otomatis ditutup sementara.".into(),
            suggestion: "Ini bisa normal pada operasi EPS; jika tidak diinginkan, perbesar kapasitas tangki atau atur kontrol pompa.".into(),
        };
    }

    // Fallback umum: tetap tampilkan pesan asli dengan konteks ramah pengguna
    TranslatedMessage {
        raw: trimmed.to_string(),
        code: None,
        title: "Peringatan / Catatan Solver EPANET".into(),
        explanation: trimmed.to_string(),
        suggestion: "Buka View Report (.rpt) untuk melihat konteks lengkap pada jam kejadian.".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_translate_error_106_and_warning_6() {
        let t1 = translate_epanet_message("EN_report warning: EPANET 106: Error 106: no results saved to report on");
        assert_eq!(t1.code.as_deref(), Some("ERROR 106"));
        assert!(t1.explanation.contains("laporan"));

        let t2 = translate_epanet_message("WARNING: Negative pressures at 06:00:00 hrs.");
        assert_eq!(t2.code.as_deref(), Some("WARNING 6"));
        assert!(t2.explanation.contains("tekanan"));
    }
}
