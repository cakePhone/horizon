use horizon_mod_package::packages::adjacent_manifests;
fn main(){
let path=std::path::PathBuf::from(std::env::args_os().nth(1).unwrap());
for _ in 0..8 {
let start=std::time::Instant::now();
let mods=adjacent_manifests(&path).unwrap();
println!("{} {:.3}",mods.len(),start.elapsed().as_secs_f64()*1000.);
for (i,m) in mods.iter().enumerate(){assert_eq!(m.manifest.id,format!("mod{i:03}"));}
}
}
