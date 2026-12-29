//! What common programs are, so that the list explains itself without any AI.
//!
//! To add a program, add its id to an entry, or add an entry. An id is the name that systemd, the menu or the command line
//! gives to the program, in lower case. `telltop --show-prompt` lists the heavy ones of your machine that are missing here.
//! Leave out what `find` takes care of: versions, instances such as `@18-main`, and `com.google.` in `com.google.chrome`.
//! Names that could be anything, such as `server`, do not belong here.

use crate::names::Label;
use crate::text::Text;

struct Entry {
    /// With `service:` or `program:` in front when the same word means something else elsewhere.
    ids: &'static [&'static str],
    /// Empty when the name that the machine has is better.
    name: &'static str,
    /// What it is, in up to 34 characters, the room that the list has when the detail is beside it. Then what happens when
    /// it closes, in up to 100.
    en: (&'static str, &'static str),
    pt: (&'static str, &'static str),
    es: (&'static str, &'static str),
}

/// `id` is the id of an app, or `image:` and the image that a container runs.
pub fn find(id: &str, text: &Text) -> Option<Label> {
    let id = id.to_lowercase();
    let (kind, name) = id.strip_prefix("user-").unwrap_or(&id).split_once(':')?;
    // `postgresql@18-main`, but not `@openai/codex`.
    let (unit, instance) = name.split_once('@').filter(|(unit, _)| !unit.is_empty()).unwrap_or((name, ""));
    // The version or the port tells two of them apart. The address of a connection does not help anyone.
    let numbered = instance.starts_with(|c: char| c.is_ascii_digit()) && !instance.contains(':');
    let last = match kind {
        // After the last dot of a script comes its type, such as `index.php`.
        "program" | "image" => unit.rsplit('/').next(),
        // `com.google.chrome`, `snap.firefox.firefox`.
        _ => unit.rsplit('.').next(),
    };
    let last = last.unwrap_or(unit);
    let ((plain, version), (last_plain, last_version)) = (split_version(unit), split_version(last));
    let (entry, version) = [
        (name, ""),
        (unit, if numbered { instance } else { "" }),
        (last, ""),
        (&plain, version),
        (&last_plain, last_version),
    ]
    .into_iter()
    .find_map(|(name, version)| Some((entry(&format!("{kind}:{name}")).or_else(|| entry(name))?, version)))?;

    let (what, on_close) = match text.tag {
        "pt-BR" => entry.pt,
        "es" => entry.es,
        _ => entry.en,
    };
    let name = if entry.name.is_empty() { String::new() } else { format!("{} {version}", entry.name) };
    Some(Label { name: name.trim_end().into(), what: what.into(), on_close: on_close.into() })
}

fn entry(id: &str) -> Option<&'static Entry> {
    ENTRIES.iter().find(|entry| entry.ids.contains(&id))
}

/// `php8.5-fpm` gives `php-fpm` and `8.5`.
fn split_version(name: &str) -> (String, &str) {
    let Some(start) = name.find(|c: char| c.is_ascii_digit()) else { return (name.into(), "") };
    let end = name[start..].find(|c: char| !c.is_ascii_digit() && c != '.').map_or(name.len(), |n| start + n);
    (format!("{}{}", name[..start].trim_end_matches('-'), &name[end..]), name[start..end].trim_end_matches('.'))
}

// Texts that many programs share.

const BROWSER: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Web browser", "The tabs close. Most of the time they can be restored when it opens again."),
    pt: ("Navegador de internet", "As abas fecham. Quase sempre dá para restaurar todas ao abrir de novo."),
    es: ("Navegador de internet", "Las pestañas se cierran. Casi siempre se pueden restaurar al abrirlo de nuevo."),
};
const CHAT: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Messages with people and groups", "You stop getting messages and calls until you open it again."),
    pt: ("Mensagens com pessoas e grupos", "Você deixa de receber mensagens e chamadas até abrir de novo."),
    es: ("Mensajes con personas y grupos", "Dejas de recibir mensajes y llamadas hasta que lo abras de nuevo."),
};
const MAIL: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Email program", "New email does not arrive until you open it again."),
    pt: ("Programa de e-mail", "Os e-mails novos não chegam até você abrir de novo."),
    es: ("Programa de correo", "El correo nuevo no llega hasta que lo abras de nuevo."),
};
const REMOTE: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Remote access to other computers", "The remote sessions in progress end."),
    pt: ("Acesso remoto a outro computador", "As sessões remotas em andamento terminam."),
    es: ("Acceso remoto a otro equipo", "Las sesiones remotas en curso terminan."),
};
const REMOTE_HERE: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Remote access to this screen", "Nobody can connect to this computer until it is back."),
    pt: ("Acesso remoto a esta tela", "Ninguém consegue se conectar a este computador até ele voltar."),
    es: ("Acceso remoto a esta pantalla", "Nadie puede conectarse a este equipo hasta que vuelva."),
};
const SYNC: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Syncs your files", "The files stop syncing until it is back."),
    pt: ("Sincroniza os seus arquivos", "Os arquivos deixam de sincronizar até ele voltar."),
    es: ("Sincroniza tus archivos", "Los archivos dejan de sincronizarse hasta que vuelva."),
};
const TORRENT: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Downloads torrents", "The downloads stop, and go on when you open it again."),
    pt: ("Baixa torrents", "Os downloads param e continuam quando você abrir de novo."),
    es: ("Descarga torrents", "Las descargas se detienen y siguen cuando lo abras de nuevo."),
};
const OFFICE: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Documents, spreadsheets and slides", "What was not saved may be lost."),
    pt: ("Textos, planilhas e apresentações", "O que não foi salvo pode se perder."),
    es: ("Documentos y hojas de cálculo", "Se puede perder lo que no esté guardado."),
};
const PLAYER: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Plays music and video", "What is playing stops."),
    pt: ("Toca música e vídeo", "A música ou o vídeo para de tocar."),
    es: ("Reproduce música y video", "Se detiene la música o el video."),
};
const CREATIVE: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Editor of images, sound and video", "Work that was not saved is lost."),
    pt: ("Editor de imagem, som ou vídeo", "O trabalho que não foi salvo se perde."),
    es: ("Editor de imagen, sonido o video", "Se pierde el trabajo que no esté guardado."),
};
const GAMES: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Store and launcher of games", "The downloads stop, and a game that it started may close."),
    pt: ("Loja e menu de jogos", "Os downloads param, e um jogo aberto por ele pode fechar."),
    es: ("Tienda y menú de juegos", "Las descargas se detienen y un juego abierto por él puede cerrarse."),
};
const PASSWORDS: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Password vault", "The passwords stay safe. You unlock it again when you need one."),
    pt: ("Cofre de senhas", "As senhas continuam guardadas. Você desbloqueia de novo quando precisar."),
    es: ("Bóveda de contraseñas", "Las contraseñas siguen a salvo. La desbloqueas de nuevo cuando la necesites."),
};
const FILES: Entry = Entry {
    ids: &[],
    name: "",
    en: ("File manager", "Its windows close, and a copy in progress stops."),
    pt: ("Gerenciador de arquivos", "As janelas dele fecham, e uma cópia em andamento é interrompida."),
    es: ("Gestor de archivos", "Sus ventanas se cierran y una copia en curso se detiene."),
};
const STORE: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Store for programs and updates", "An installation in progress may stop. Installed programs stay."),
    pt: ("Loja de programas e atualizações", "Uma instalação em andamento pode parar. Os programas instalados ficam."),
    es: ("Tienda de programas", "Una instalación en curso puede detenerse. Lo instalado se queda."),
};
const VIRTUAL_MACHINE: Entry = Entry {
    ids: &[],
    name: "",
    en: ("A computer inside this one", "The virtual machine turns off as if the power had failed."),
    pt: ("Um computador dentro deste", "A máquina virtual desliga como em uma queda de energia."),
    es: ("Un equipo dentro de este", "La máquina virtual se apaga como en un corte de luz."),
};
const CODE_EDITOR: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Code editor", "The terminals and tasks inside it stop. Save your files first."),
    pt: ("Editor de código", "Os terminais e as tarefas dentro dele param. Salve os arquivos antes."),
    es: ("Editor de código", "Las terminales y tareas que tiene dentro se detienen. Guarda los archivos antes."),
};
const TEXT_EDITOR: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Text editor", "What was not saved may be lost."),
    pt: ("Editor de texto", "O que não foi salvo pode se perder."),
    es: ("Editor de texto", "Se puede perder lo que no esté guardado."),
};
const AGENT: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Coding assistant", "The open conversations stop. Each one can be resumed later."),
    pt: ("Assistente de programação", "As conversas abertas param. Dá para retomar cada uma depois."),
    es: ("Asistente de programación", "Las conversaciones abiertas se detienen. Puedes retomarlas después."),
};
const TERMINAL: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Window for typing commands", "The commands that run in its windows stop."),
    pt: ("Janela para digitar comandos", "Os comandos que rodam nas janelas dele param."),
    es: ("Ventana para escribir comandos", "Los comandos que corren en sus ventanas se detienen."),
};
const MULTIPLEXER: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Terminals in the background", "All the terminals inside it close, with what runs in them."),
    pt: ("Terminais em segundo plano", "Todos os terminais dentro dele fecham, com o que roda neles."),
    es: ("Terminales en segundo plano", "Se cierran todas sus terminales, con lo que corre en ellas."),
};
const SHELL: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Reads and runs typed commands", "The command in progress stops."),
    pt: ("Lê e executa comandos digitados", "O comando em andamento é interrompido."),
    es: ("Lee y ejecuta comandos escritos", "El comando en curso se interrumpe."),
};
const LANGUAGE: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Language that runs another program", "The program that it runs stops."),
    pt: ("Linguagem que roda outro programa", "O programa que ela roda deixa de funcionar."),
    es: ("Lenguaje que ejecuta otro programa", "El programa que ejecuta deja de funcionar."),
};
const JAVASCRIPT: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Runs programs in JavaScript", "The program that it runs stops."),
    pt: ("Roda programas em JavaScript", "O programa que ele roda deixa de funcionar."),
    es: ("Ejecuta programas en JavaScript", "El programa que ejecuta deja de funcionar."),
};
const BUILD: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Turns source code into programs", "The build in progress stops, and has to be started again."),
    pt: ("Transforma código em programas", "A compilação em andamento se perde, e é preciso começar de novo."),
    es: ("Convierte código en programas", "La compilación en curso se detiene y hay que empezarla de nuevo."),
};
const PACKAGES: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Packages and scripts of a project", "The installation or the script in progress stops."),
    pt: ("Pacotes e scripts de um projeto", "A instalação ou o script em andamento é interrompido."),
    es: ("Paquetes y scripts de un proyecto", "La instalación o el script en curso se interrumpe."),
};
const CODE_CHECKER: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Checks the code in the editor", "The editor has no suggestions or warnings until it is back."),
    pt: ("Confere o código no editor", "O editor fica sem sugestões e avisos até ele voltar."),
    es: ("Revisa el código en el editor", "El editor se queda sin sugerencias ni avisos hasta que vuelva."),
};
const WEB_PROJECT: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Web project in development", "The project stops opening in the browser until you start it again."),
    pt: ("Projeto web em desenvolvimento", "O projeto para de abrir no navegador até você iniciar de novo."),
    es: ("Proyecto web en desarrollo", "El proyecto deja de abrirse en el navegador hasta que lo inicies."),
};
const WEB_APP: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Serves a web app", "The app stops answering."),
    pt: ("Põe um sistema web no ar", "O sistema para de responder."),
    es: ("Pone en línea una aplicación web", "La aplicación deja de responder."),
};
const BACKGROUND_TASKS: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Task queue of an app", "Those tasks wait until it is back."),
    pt: ("Fila de tarefas de um sistema", "Essas tarefas esperam até ele voltar."),
    es: ("Cola de tareas de una aplicación", "Esas tareas esperan hasta que vuelva."),
};
const API_TOOL: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Tool for testing APIs", "The requests in progress stop."),
    pt: ("Ferramenta para testar APIs", "As requisições em andamento param."),
    es: ("Herramienta para probar APIs", "Las solicitudes en curso se detienen."),
};
const AI_MODELS: Entry = Entry {
    ids: &[],
    name: "",
    en: ("AI models on this computer", "Programs that use its models get no answer until it is back."),
    pt: ("Modelos de IA neste computador", "Os programas que usam os modelos dele ficam sem resposta até ele voltar."),
    es: (
        "Modelos de IA en este equipo",
        "Los programas que usan sus modelos se quedan sin respuesta hasta que vuelva.",
    ),
};
const DATABASE: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Database of other programs", "Programs that keep their data in it stop working until it is back."),
    pt: ("Banco de dados de outros programas", "Os programas que guardam dados nele param até ele voltar."),
    es: (
        "Base de datos de otros programas",
        "Los programas que guardan sus datos en ella se detienen hasta que vuelva.",
    ),
};
const DATABASE_TOOL: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Looks into databases", "The queries in progress stop. The databases go on."),
    pt: ("Consulta a bancos de dados", "As consultas em andamento param. Os bancos continuam."),
    es: ("Consulta de bases de datos", "Las consultas en curso se detienen. Las bases de datos siguen."),
};
const CACHE: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Fast memory of other programs", "The programs that use it get slow or stop until it is back."),
    pt: ("Memória rápida de outros programas", "Os programas que o usam ficam lentos ou param até ele voltar."),
    es: ("Memoria rápida de otros programas", "Los programas que lo usan van lentos o se detienen hasta que vuelva."),
};
const WEB_SERVER: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Web server", "The sites and apps that go through it stop answering."),
    pt: ("Servidor web", "Os sites e sistemas que passam por ele param de responder."),
    es: ("Servidor web", "Los sitios y aplicaciones que pasan por él dejan de responder."),
};
const QUEUE: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Carries messages between apps", "The apps that talk through it stop getting messages."),
    pt: ("Leva mensagens entre sistemas", "Os sistemas que conversam por ele param de receber mensagens."),
    es: ("Lleva mensajes entre aplicaciones", "Las aplicaciones que se comunican por él dejan de recibir mensajes."),
};
const SEARCH_ENGINE: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Search engine of other programs", "Searches in those programs fail until it is back."),
    pt: ("Busca usada por outros programas", "As buscas nesses programas falham até ele voltar."),
    es: ("Búsqueda de otros programas", "Las búsquedas en esos programas fallan hasta que vuelva."),
};
const MONITORING: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Charts and alerts about servers", "No numbers are collected or shown until it is back."),
    pt: ("Gráficos e alertas de servidores", "Nenhum número é coletado ou mostrado até ele voltar."),
    es: ("Gráficos y alertas de servidores", "No se recopilan ni se muestran números hasta que vuelva."),
};
const AUTOMATION: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Runs automations", "The automations stop until it is back."),
    pt: ("Executa automações", "As automações param até ele voltar."),
    es: ("Ejecuta automatizaciones", "Las automatizaciones se detienen hasta que vuelva."),
};
const MEDIA_SERVER: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Films and music for other devices", "What is playing on the other devices stops."),
    pt: ("Filmes e músicas para a casa toda", "Os outros aparelhos param de tocar."),
    es: ("Películas y música para la casa", "Se detiene lo que se reproduce en los otros dispositivos."),
};
const CODE_HOST: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Code projects and their history", "The projects stop opening until it is back."),
    pt: ("Projetos de código e histórico", "Os projetos param de abrir até ele voltar."),
    es: ("Proyectos de código e historial", "Los proyectos dejan de abrirse hasta que vuelva."),
};
const TUNNEL: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Local service open to the internet", "The public address stops working."),
    pt: ("Serviço local aberto na internet", "O endereço público para de funcionar."),
    es: ("Servicio local abierto a internet", "La dirección pública deja de funcionar."),
};
const TEST_MAIL: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Test emails of a project", "The project cannot send test emails until it is back."),
    pt: ("E-mails de teste de um projeto", "O projeto não consegue enviar e-mails de teste até ele voltar."),
    es: ("Correos de prueba de un proyecto", "El proyecto no puede enviar correos de prueba hasta que vuelva."),
};
const KUBERNETES: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Runs groups of containers", "No container is started or repaired until it is back."),
    pt: ("Roda grupos de containers", "Nenhum container é iniciado ou recuperado até ele voltar."),
    es: ("Ejecuta grupos de contenedores", "Ningún contenedor se inicia ni se recupera hasta que vuelva."),
};
const KEEPER: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Keeps other programs running", "The programs that it takes care of stop."),
    pt: ("Mantém outros programas rodando", "Os programas de que ele cuida param."),
    es: ("Mantiene otros programas en marcha", "Los programas que cuida se detienen."),
};
const LOG: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Messages of the system (log)", "New messages are not kept until it is back."),
    pt: ("Mensagens do sistema (log)", "As mensagens novas não são guardadas até ele voltar."),
    es: ("Mensajes del sistema (log)", "Los mensajes nuevos no se guardan hasta que vuelva."),
};
const MEMORY_GUARD: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Protects against lack of memory", "The computer may freeze if memory runs out."),
    pt: ("Protege contra falta de memória", "O computador pode travar se a memória acabar."),
    es: ("Protege contra la falta de memoria", "El equipo puede congelarse si se acaba la memoria."),
};
const NETWORK: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Connects to Wi-Fi, cable and VPN", "Wi-Fi and VPN drop until it is back."),
    pt: ("Conecta ao Wi-Fi, ao cabo e à VPN", "O Wi-Fi e a VPN caem até ele voltar."),
    es: ("Conecta a Wi-Fi, cable y VPN", "El Wi-Fi y la VPN se caen hasta que vuelva."),
};
const WIFI: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Connects to Wi-Fi with a password", "Wi-Fi drops until it is back."),
    pt: ("Conecta a redes Wi-Fi com senha", "O Wi-Fi cai até ele voltar."),
    es: ("Conecta a Wi-Fi con contraseña", "El Wi-Fi se cae hasta que vuelva."),
};
const VPN: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Private network between computers", "The computers of that network cannot be reached."),
    pt: ("Rede privada entre computadores", "Os computadores dessa rede ficam inacessíveis."),
    es: ("Red privada entre equipos", "Los equipos de esa red quedan inaccesibles."),
};
const FIREWALL: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Decides which connections get in", "The computer is less protected until it is back."),
    pt: ("Decide quais conexões entram", "O computador fica menos protegido até ele voltar."),
    es: ("Decide qué conexiones entran", "El equipo queda menos protegido hasta que vuelva."),
};
const INTRUDERS: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Blocks whoever guesses passwords", "Repeated attempts are not blocked until it is back."),
    pt: ("Barra quem tenta adivinhar senhas", "Tentativas repetidas não são bloqueadas até ele voltar."),
    es: ("Frena a quien adivina contraseñas", "Los intentos repetidos no se bloquean hasta que vuelva."),
};
const PRINTING: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Printing service", "Printing may fail until it is back."),
    pt: ("Serviço de impressão", "A impressão pode falhar até ele voltar."),
    es: ("Servicio de impresión", "La impresión puede fallar hasta que vuelva."),
};
const CLOCK: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Keeps the clock right", "The clock may slowly drift until it is back."),
    pt: ("Mantém o relógio certo", "O relógio pode atrasar ou adiantar aos poucos até ele voltar."),
    es: ("Mantiene el reloj en hora", "El reloj puede desviarse poco a poco hasta que vuelva."),
};
const KEYS: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Remembers the unlocked keys", "You have to type the password of your keys again."),
    pt: ("Lembra as chaves já desbloqueadas", "Você precisa digitar de novo a senha das suas chaves."),
    es: ("Recuerda las claves desbloqueadas", "Tienes que escribir de nuevo la contraseña de tus claves."),
};
const KEYRING: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Keeps saved passwords", "Programs ask for the saved passwords again."),
    pt: ("Guarda as senhas salvas", "Os programas pedem de novo as senhas salvas."),
    es: ("Guarda las contraseñas", "Los programas vuelven a pedir las contraseñas guardadas."),
};
const UPDATE_NOTICE: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Says when there are updates", "The notices stop until you log in again."),
    pt: ("Avisa quando há atualizações", "Os avisos param até você entrar de novo na sessão."),
    es: ("Avisa cuando hay actualizaciones", "Los avisos se detienen hasta que inicies sesión de nuevo."),
};
const INSTALLER: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Installs and updates programs", "An installation in progress may be left half done."),
    pt: ("Instala e atualiza programas", "Uma instalação em andamento pode ficar pela metade."),
    es: ("Instala y actualiza programas", "Una instalación en curso puede quedar a medias."),
};
const POWER: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Balances speed and battery life", "The power mode cannot be changed until it is back."),
    pt: ("Equilibra velocidade e bateria", "O modo de energia não pode ser trocado até ele voltar."),
    es: ("Equilibra velocidad y batería", "El modo de energía no se puede cambiar hasta que vuelva."),
};
const CRASH_REPORT: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Collects reports of crashes", "New crashes are not reported until it is back."),
    pt: ("Recolhe relatórios de falhas", "As falhas novas não são relatadas até ele voltar."),
    es: ("Recopila informes de fallos", "Los fallos nuevos no se informan hasta que vuelva."),
};
const LOGIN_SCREEN: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Login screen", "Your session ends, and the open programs close."),
    pt: ("Tela de login", "A sua sessão termina, e os programas abertos fecham."),
    es: ("Pantalla de inicio de sesión", "Tu sesión termina y los programas abiertos se cierran."),
};
const DESKTOP: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Desktop, bar and menus", "The desktop disappears, and your session may end."),
    pt: ("Área de trabalho, barra e menus", "A área de trabalho some, e a sua sessão pode terminar."),
    es: ("Escritorio, barra y menús", "El escritorio desaparece y tu sesión puede terminar."),
};
const WINDOWS: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Draws and moves the windows", "Your session may end, with everything that is open."),
    pt: ("Desenha e move as janelas", "A sua sessão pode terminar, com tudo o que está aberto."),
    es: ("Dibuja y mueve las ventanas", "Tu sesión puede terminar, con todo lo que está abierto."),
};
const SESSION: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Keeps your session open", "Your session ends, and the open programs close."),
    pt: ("Mantém a sua sessão aberta", "A sua sessão termina, e os programas abertos fecham."),
    es: ("Mantiene tu sesión abierta", "Tu sesión termina y los programas abiertos se cierran."),
};
const BAR: Entry = Entry {
    ids: &[],
    name: "",
    en: (
        "Bar with the clock and the menus",
        "The bar disappears. If it does not come back by itself, it does when you log in again.",
    ),
    pt: ("Barra com o relógio e os menus", "A barra some. Se não voltar sozinha, volta quando você entrar de novo."),
    es: (
        "Barra con el reloj y los menús",
        "La barra desaparece. Si no vuelve sola, vuelve cuando inicies sesión de nuevo.",
    ),
};
const DOCK: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Bar with your favourite programs", "The bar disappears until you open it again."),
    pt: ("Barra com os programas favoritos", "A barra some até você abrir de novo."),
    es: ("Barra con tus programas favoritos", "La barra desaparece hasta que la abras de nuevo."),
};
const DESKTOP_ICONS: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Desktop icons and wallpaper", "The icons and the wallpaper disappear until you log in again."),
    pt: ("Ícones e fundo da área de trabalho", "Os ícones e o papel de parede somem até você entrar de novo."),
    es: ("Iconos y fondo del escritorio", "Los iconos y el fondo desaparecen hasta que inicies sesión de nuevo."),
};
const FILES_AND_DESKTOP: Entry = Entry {
    ids: &[],
    name: "",
    en: ("File manager and desktop icons", "Its windows close, and the icons and the wallpaper may disappear."),
    pt: ("Arquivos e área de trabalho", "As janelas dele fecham, e os ícones e o papel de parede podem sumir."),
    es: ("Archivos y escritorio", "Sus ventanas se cierran, y los iconos y el fondo pueden desaparecer."),
};
const WALLPAPER: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Shows the wallpaper", "The wallpaper disappears until you log in again."),
    pt: ("Mostra o papel de parede", "O papel de parede some até você entrar de novo."),
    es: ("Muestra el fondo de pantalla", "El fondo de pantalla desaparece hasta que inicies sesión de nuevo."),
};
const NOTIFICATIONS: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Shows the notifications", "Notifications do not appear until it is back."),
    pt: ("Mostra as notificações", "As notificações não aparecem até ele voltar."),
    es: ("Muestra las notificaciones", "Las notificaciones no aparecen hasta que vuelva."),
};
const LAUNCHER: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Opens programs from the keyboard", "Its window closes, and its shortcut may fail until you log in again."),
    pt: ("Abre programas pelo teclado", "A janela dele fecha, e o atalho pode falhar até você entrar de novo."),
    es: (
        "Abre programas desde el teclado",
        "Su ventana se cierra, y su atajo puede fallar hasta que inicies sesión de nuevo.",
    ),
};
const IDLE: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Locks the screen when you are away", "The screen no longer locks or turns off by itself."),
    pt: ("Bloqueia a tela quando você sai", "A tela deixa de bloquear e de apagar sozinha."),
    es: ("Bloquea la pantalla si te vas", "La pantalla ya no se bloquea ni se apaga sola."),
};
const LOCK: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Locks the screen", "The screen stays locked, and only another terminal gets you out of it."),
    pt: ("Bloqueia a tela", "A tela continua bloqueada, e só dá para sair dela por outro terminal."),
    es: ("Bloquea la pantalla", "La pantalla sigue bloqueada, y solo se sale de ella desde otra terminal."),
};
const EFFECTS: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Shadows and transparency", "The effects disappear. The windows stay open."),
    pt: ("Sombras e transparência", "Os efeitos somem. As janelas continuam abertas."),
    es: ("Sombras y transparencia", "Los efectos desaparecen. Las ventanas siguen abiertas."),
};
const SHORTCUTS: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Keyboard shortcuts", "The shortcuts stop working until you log in again."),
    pt: ("Atalhos do teclado", "Os atalhos param de funcionar até você entrar de novo."),
    es: ("Atajos de teclado", "Los atajos dejan de funcionar hasta que inicies sesión de nuevo."),
};
const NIGHT_LIGHT: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Warmer screen colours at night", "The screen goes back to its normal colours."),
    pt: ("Deixa a tela amarelada à noite", "A tela volta às cores normais."),
    es: ("Pantalla más cálida de noche", "La pantalla vuelve a sus colores normales."),
};
const CLIPBOARD: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Remembers what you copied", "You can only paste the last thing you copied."),
    pt: ("Guarda o que você copiou", "Só dá para colar a última coisa copiada."),
    es: ("Recuerda lo que copiaste", "Solo puedes pegar lo último que copiaste."),
};
const ADMIN_PASSWORD: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Asks for the admin password", "Programs cannot ask for that password until you log in again."),
    pt: ("Pede a senha de administrador", "Os programas não conseguem pedir essa senha até você entrar de novo."),
    es: (
        "Pide la clave de administrador",
        "Los programas no pueden pedir esa clave hasta que inicies sesión de nuevo.",
    ),
};
const DESKTOP_SETTINGS: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Theme, keyboard and other settings", "Some settings stop working until you log in again."),
    pt: ("Tema, teclado e outros ajustes", "Parte dos ajustes deixa de valer até você entrar de novo."),
    es: ("Tema, teclado y otros ajustes", "Parte de los ajustes deja de funcionar hasta que inicies sesión de nuevo."),
};
const CINNAMON_SETTINGS: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Part of the Cinnamon settings", "This part of the settings stops working until you log in again."),
    pt: ("Parte dos ajustes do Cinnamon", "Essa parte dos ajustes para de funcionar até você entrar de novo."),
    es: (
        "Parte de los ajustes de Cinnamon",
        "Esta parte de los ajustes deja de funcionar hasta que inicies sesión de nuevo.",
    ),
};
const DESKTOP_POWER: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Sleep, brightness and battery", "The computer may not sleep by itself, and the battery warnings stop."),
    pt: ("Suspensão, brilho e bateria", "O computador pode não suspender sozinho, e os avisos de bateria param."),
    es: ("Suspensión, brillo y batería", "El equipo puede no suspenderse solo, y los avisos de batería se detienen."),
};
const DESKTOP_PART: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Part of the desktop", "This part of the desktop stops working until you log in again."),
    pt: ("Parte da área de trabalho", "Essa parte da área de trabalho para de funcionar até você entrar de novo."),
    es: ("Parte del escritorio", "Esta parte del escritorio deja de funcionar hasta que inicies sesión de nuevo."),
};
const SCREENSHOTS: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Takes screenshots", "Its icon and its shortcut stop working until you open it again."),
    pt: ("Tira prints da tela", "O ícone e o atalho dele param de funcionar até você abrir de novo."),
    es: ("Hace capturas de pantalla", "Su icono y su atajo dejan de funcionar hasta que lo abras de nuevo."),
};
const VOLUME_ICON: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Volume icon", "The icon disappears. The sound goes on."),
    pt: ("Ícone do volume", "O ícone some. O som continua."),
    es: ("Icono de volumen", "El icono desaparece. El sonido sigue."),
};
const TYPING: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Typing: languages and accents", "Accents and other layouts may fail until you log in again."),
    pt: ("Digitação: idiomas e acentos", "Acentos e outros teclados podem falhar até você entrar de novo."),
    es: (
        "Escritura: idiomas y acentos",
        "Los acentos y otros teclados pueden fallar hasta que inicies sesión de nuevo.",
    ),
};
const PORTAL: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Dialogs to pick a file or a screen", "Some programs cannot open files or share the screen until it is back."),
    pt: (
        "Janela de escolher arquivo ou tela",
        "Alguns programas não abrem arquivos nem compartilham a tela até ele voltar.",
    ),
    es: (
        "Ventana para elegir un archivo",
        "Algunos programas no abren archivos ni comparten la pantalla hasta que vuelva.",
    ),
};
const FILE_SEARCH: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Prepares your files for search", "New files do not show up in searches until it is back."),
    pt: ("Prepara os arquivos para a busca", "Os arquivos novos não aparecem nas buscas até ele voltar."),
    es: ("Prepara los archivos para buscar", "Los archivos nuevos no aparecen en las búsquedas hasta que vuelva."),
};
const SOUND: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Sound system", "The sound stops. Some programs only get it back when you open them again."),
    pt: ("Sistema de som", "Tudo fica sem som. Alguns programas só voltam a ter som quando abertos de novo."),
    es: ("Sistema de sonido", "El sonido se detiene. Algunos programas solo lo recuperan al abrirlos de nuevo."),
};
const PHONE: Entry = Entry {
    ids: &[],
    name: "",
    en: ("Connects the phone to the computer", "The phone disconnects until it is back."),
    pt: ("Conecta o celular ao computador", "O celular desconecta até ele voltar."),
    es: ("Conecta el teléfono al equipo", "El teléfono se desconecta hasta que vuelva."),
};

static ENTRIES: &[Entry] = &[
    // Internet.
    Entry { ids: &["firefox", "firefox-esr", "firefox-bin"], name: "Firefox", ..BROWSER },
    Entry { ids: &["google-chrome", "chrome"], name: "Google Chrome", ..BROWSER },
    Entry { ids: &["chromium", "chromium-browser"], name: "Chromium", ..BROWSER },
    Entry { ids: &["brave", "brave-browser", "com.brave.browser"], name: "Brave", ..BROWSER },
    Entry { ids: &["microsoft-edge", "msedge", "com.microsoft.edge"], name: "Microsoft Edge", ..BROWSER },
    Entry { ids: &["opera"], name: "Opera", ..BROWSER },
    Entry { ids: &["vivaldi", "vivaldi-stable", "vivaldi-bin"], name: "Vivaldi", ..BROWSER },
    Entry { ids: &["librewolf", "librewolf-community"], name: "LibreWolf", ..BROWSER },
    Entry { ids: &["zen-browser", "zen-bin", "app.zen_browser.zen"], name: "Zen Browser", ..BROWSER },
    Entry { ids: &["epiphany"], name: "GNOME Web", ..BROWSER },
    Entry { ids: &["slack"], name: "Slack", ..CHAT },
    Entry { ids: &["discord", "vesktop"], name: "Discord", ..CHAT },
    Entry { ids: &["telegram-desktop", "telegram", "org.telegram.desktop"], name: "Telegram", ..CHAT },
    Entry { ids: &["signal-desktop", "org.signal.signal"], name: "Signal", ..CHAT },
    Entry { ids: &["teams", "teams-for-linux", "teams_for_linux"], name: "Microsoft Teams", ..CHAT },
    Entry { ids: &["zapzap"], name: "ZapZap", ..CHAT },
    Entry { ids: &["element-desktop", "im.riot.riot"], name: "Element", ..CHAT },
    Entry {
        ids: &["zoom"],
        name: "Zoom",
        en: ("Video calls", "The call in progress ends."),
        pt: ("Chamadas de vídeo", "A chamada em andamento termina."),
        es: ("Videollamadas", "La llamada en curso termina."),
    },
    Entry { ids: &["thunderbird", "thunderbird-bin"], name: "Thunderbird", ..MAIL },
    Entry { ids: &["evolution"], name: "Evolution", ..MAIL },
    Entry { ids: &["geary"], name: "Geary", ..MAIL },
    Entry { ids: &["rustdesk"], name: "RustDesk", ..REMOTE },
    Entry { ids: &["anydesk"], name: "AnyDesk", ..REMOTE },
    Entry { ids: &["teamviewer"], name: "TeamViewer", ..REMOTE },
    Entry { ids: &["remmina"], name: "Remmina", ..REMOTE },
    Entry { ids: &["service:rustdesk"], name: "RustDesk", ..REMOTE_HERE },
    Entry { ids: &["service:anydesk"], name: "AnyDesk", ..REMOTE_HERE },
    Entry { ids: &["teamviewerd"], name: "TeamViewer", ..REMOTE_HERE },
    Entry { ids: &["gnome-remote-desktop"], name: "GNOME Remote Desktop", ..REMOTE_HERE },
    Entry { ids: &["xrdp"], name: "xrdp", ..REMOTE_HERE },
    Entry { ids: &["dropbox"], name: "Dropbox", ..SYNC },
    Entry { ids: &["nextcloud"], name: "Nextcloud", ..SYNC },
    Entry { ids: &["syncthing"], name: "Syncthing", ..SYNC },
    Entry { ids: &["megasync"], name: "MEGA", ..SYNC },
    Entry { ids: &["insync"], name: "Insync", ..SYNC },
    Entry { ids: &["onedrive"], name: "OneDrive", ..SYNC },
    Entry { ids: &["qbittorrent"], name: "qBittorrent", ..TORRENT },
    Entry {
        ids: &["transmission", "transmission-gtk", "transmission-qt", "transmission-daemon"],
        name: "Transmission",
        ..TORRENT
    },
    // Work, media and games.
    Entry {
        ids: &[
            "soffice.bin",
            "soffice",
            "libreoffice",
            "libreoffice-startcenter",
            "libreoffice-writer",
            "libreoffice-calc",
            "libreoffice-impress",
        ],
        name: "LibreOffice",
        ..OFFICE
    },
    Entry { ids: &["onlyoffice-desktopeditors", "org.onlyoffice.desktopeditors"], name: "ONLYOFFICE", ..OFFICE },
    Entry {
        ids: &["obsidian"],
        name: "Obsidian",
        en: ("Notes in files of your own", "Nothing is lost, because it saves as you type."),
        pt: ("Anotações em arquivos seus", "Nada se perde, porque ele salva enquanto você digita."),
        es: ("Notas en archivos tuyos", "No se pierde nada, porque guarda mientras escribes."),
    },
    Entry {
        ids: &["evince", "org.gnome.papers", "okular", "xreader", "atril"],
        name: "",
        en: ("Opens PDF documents", "The documents close. Notes that were not saved are lost."),
        pt: ("Abre documentos PDF", "Os documentos fecham. Anotações não salvas se perdem."),
        es: ("Abre documentos PDF", "Los documentos se cierran. Se pierden las notas sin guardar."),
    },
    Entry { ids: &["spotify", "com.spotify.client"], name: "Spotify", ..PLAYER },
    Entry { ids: &["vlc"], name: "VLC", ..PLAYER },
    Entry { ids: &["mpv"], name: "mpv", ..PLAYER },
    Entry { ids: &["rhythmbox"], name: "Rhythmbox", ..PLAYER },
    Entry { ids: &["totem"], name: "GNOME Videos", ..PLAYER },
    Entry { ids: &["gimp"], name: "GIMP", ..CREATIVE },
    Entry { ids: &["inkscape"], name: "Inkscape", ..CREATIVE },
    Entry { ids: &["krita"], name: "Krita", ..CREATIVE },
    Entry {
        ids: &["blender"],
        name: "Blender",
        en: ("3D models and animation", CREATIVE.en.1),
        pt: ("Modelos e animações em 3D", CREATIVE.pt.1),
        es: ("Modelos y animaciones en 3D", CREATIVE.es.1),
    },
    Entry { ids: &["kdenlive"], name: "Kdenlive", ..CREATIVE },
    Entry { ids: &["darktable"], name: "darktable", ..CREATIVE },
    Entry { ids: &["audacity"], name: "Audacity", ..CREATIVE },
    Entry {
        ids: &["obs", "com.obsproject.studio"],
        name: "OBS Studio",
        en: ("Records and streams the screen", "The recording or the live stream ends."),
        pt: ("Grava e transmite a tela", "A gravação ou a transmissão ao vivo termina."),
        es: ("Graba y transmite la pantalla", "La grabación o la transmisión en vivo termina."),
    },
    Entry { ids: &["steam"], name: "Steam", ..GAMES },
    Entry { ids: &["lutris"], name: "Lutris", ..GAMES },
    Entry { ids: &["heroic", "com.heroicgameslauncher.hgl"], name: "Heroic Games Launcher", ..GAMES },
    Entry { ids: &["bitwarden", "com.bitwarden.desktop"], name: "Bitwarden", ..PASSWORDS },
    Entry { ids: &["keepassxc"], name: "KeePassXC", ..PASSWORDS },
    Entry { ids: &["1password"], name: "1Password", ..PASSWORDS },
    Entry { ids: &["nautilus"], name: "GNOME Files", ..FILES },
    Entry { ids: &["dolphin"], name: "Dolphin", ..FILES },
    Entry { ids: &["nemo"], name: "Nemo", ..FILES },
    Entry { ids: &["thunar"], name: "Thunar", ..FILES },
    Entry { ids: &["cosmic-files"], name: "COSMIC Files", ..FILES },
    Entry { ids: &["caja"], name: "Caja", ..FILES_AND_DESKTOP },
    Entry { ids: &["pcmanfm"], name: "PCManFM", ..FILES_AND_DESKTOP },
    Entry { ids: &["pcmanfm-qt"], name: "PCManFM-Qt", ..FILES_AND_DESKTOP },
    Entry { ids: &["gnome-software", "org.gnome.software"], name: "GNOME Software", ..STORE },
    Entry { ids: &["snap-store"], name: "App Center", ..STORE },
    Entry { ids: &["plasma-discover", "org.kde.discover"], name: "Discover", ..STORE },
    Entry { ids: &["virtualbox", "virtualboxvm"], name: "VirtualBox", ..VIRTUAL_MACHINE },
    Entry { ids: &["qemu-system-x86_64", "qemu-system-aarch64", "qemu-kvm"], name: "QEMU", ..VIRTUAL_MACHINE },
    Entry { ids: &["vmware-vmx"], name: "VMware", ..VIRTUAL_MACHINE },
    Entry {
        ids: &["wine", "wineserver", "wine64-preloader", "com.usebottles.bottles"],
        name: "Wine",
        en: ("Runs Windows programs", "The Windows programs that are open close."),
        pt: ("Roda programas do Windows", "Os programas do Windows que estão abertos fecham."),
        es: ("Ejecuta programas de Windows", "Los programas de Windows que están abiertos se cierran."),
    },
    // Writing code.
    Entry { ids: &["code", "vscode", "code-insiders"], name: "Visual Studio Code", ..CODE_EDITOR },
    Entry { ids: &["codium", "vscodium"], name: "VSCodium", ..CODE_EDITOR },
    Entry { ids: &["cursor"], name: "Cursor", ..CODE_EDITOR },
    Entry { ids: &["windsurf"], name: "Windsurf", ..CODE_EDITOR },
    Entry { ids: &["zed", "zed-editor"], name: "Zed", ..CODE_EDITOR },
    Entry { ids: &["sublime_text", "com.sublimetext.three"], name: "Sublime Text", ..CODE_EDITOR },
    Entry { ids: &["idea", "jetbrains-idea", "jetbrains-idea-ce"], name: "IntelliJ IDEA", ..CODE_EDITOR },
    Entry { ids: &["pycharm", "jetbrains-pycharm", "jetbrains-pycharm-ce"], name: "PyCharm", ..CODE_EDITOR },
    Entry { ids: &["webstorm", "jetbrains-webstorm"], name: "WebStorm", ..CODE_EDITOR },
    Entry { ids: &["phpstorm", "jetbrains-phpstorm"], name: "PhpStorm", ..CODE_EDITOR },
    Entry { ids: &["android-studio", "jetbrains-studio", "androidstudio"], name: "Android Studio", ..CODE_EDITOR },
    Entry { ids: &["gnome-text-editor", "org.gnome.texteditor", "gedit"], name: "GNOME Text Editor", ..TEXT_EDITOR },
    Entry { ids: &["kate", "kwrite"], name: "Kate", ..TEXT_EDITOR },
    Entry { ids: &["vim", "vi"], name: "Vim", ..TEXT_EDITOR },
    Entry { ids: &["nvim"], name: "Neovim", ..TEXT_EDITOR },
    Entry { ids: &["emacs"], name: "Emacs", ..TEXT_EDITOR },
    Entry { ids: &["program:claude", "claude-code"], name: "Claude Code", ..AGENT },
    Entry { ids: &["program:codex"], name: "Codex", ..AGENT },
    Entry { ids: &["program:gemini", "gemini-cli"], name: "Gemini CLI", ..AGENT },
    Entry { ids: &["opencode", "opencode-ai"], name: "OpenCode", ..AGENT },
    Entry { ids: &["program:copilot"], name: "GitHub Copilot", ..AGENT },
    Entry { ids: &["cursor-agent"], name: "Cursor Agent", ..AGENT },
    Entry { ids: &["aider"], name: "Aider", ..AGENT },
    Entry { ids: &["x-terminal-emulator"], name: "Terminal", ..TERMINAL },
    Entry {
        ids: &["gnome-terminal", "gnome-terminal-server", "org.gnome.terminal"],
        name: "GNOME Terminal",
        ..TERMINAL
    },
    Entry { ids: &["ptyxis"], name: "Ptyxis", ..TERMINAL },
    Entry { ids: &["kgx", "org.gnome.console"], name: "GNOME Console", ..TERMINAL },
    Entry { ids: &["konsole"], name: "Konsole", ..TERMINAL },
    Entry { ids: &["terminator"], name: "Terminator", ..TERMINAL },
    Entry { ids: &["alacritty"], name: "Alacritty", ..TERMINAL },
    Entry { ids: &["kitty"], name: "kitty", ..TERMINAL },
    Entry { ids: &["ghostty"], name: "Ghostty", ..TERMINAL },
    Entry { ids: &["wezterm", "wezterm-gui"], name: "WezTerm", ..TERMINAL },
    Entry { ids: &["foot", "foot-server", "footclient"], name: "foot", ..TERMINAL },
    Entry { ids: &["xterm", "uxterm"], name: "XTerm", ..TERMINAL },
    Entry { ids: &["urxvt", "urxvtd"], name: "urxvt", ..TERMINAL },
    Entry { ids: &["xfce4-terminal"], name: "Xfce Terminal", ..TERMINAL },
    Entry { ids: &["lxterminal"], name: "LXTerminal", ..TERMINAL },
    Entry { ids: &["qterminal"], name: "QTerminal", ..TERMINAL },
    Entry { ids: &["mate-terminal"], name: "MATE Terminal", ..TERMINAL },
    Entry { ids: &["cosmic-term"], name: "COSMIC Terminal", ..TERMINAL },
    Entry { ids: &["tilix"], name: "Tilix", ..TERMINAL },
    Entry { ids: &["guake"], name: "Guake", ..TERMINAL },
    Entry { ids: &["tilda"], name: "Tilda", ..TERMINAL },
    Entry { ids: &["yakuake"], name: "Yakuake", ..TERMINAL },
    Entry { ids: &["tmux"], name: "tmux", ..MULTIPLEXER },
    Entry { ids: &["program:screen"], name: "GNU Screen", ..MULTIPLEXER },
    Entry { ids: &["zellij"], name: "Zellij", ..MULTIPLEXER },
    Entry { ids: &["bash"], name: "Bash", ..SHELL },
    Entry { ids: &["zsh"], name: "Zsh", ..SHELL },
    Entry { ids: &["fish"], name: "fish", ..SHELL },
    Entry { ids: &["node", "nodejs"], name: "Node.js", ..JAVASCRIPT },
    Entry { ids: &["deno"], name: "Deno", ..JAVASCRIPT },
    Entry { ids: &["bun"], name: "Bun", ..JAVASCRIPT },
    Entry { ids: &["python"], name: "Python", ..LANGUAGE },
    Entry { ids: &["php"], name: "PHP", ..LANGUAGE },
    Entry { ids: &["java"], name: "Java", ..LANGUAGE },
    Entry { ids: &["ruby"], name: "Ruby", ..LANGUAGE },
    Entry { ids: &["perl"], name: "Perl", ..LANGUAGE },
    Entry {
        ids: &["dotnet"],
        name: ".NET",
        en: ("Runs programs in C#", "The program that it runs stops."),
        pt: ("Roda programas em C#", "O programa que ele roda deixa de funcionar."),
        es: ("Ejecuta programas en C#", "El programa que ejecuta deja de funcionar."),
    },
    Entry { ids: &["cargo", "rustc"], name: "Cargo", ..BUILD },
    Entry { ids: &["gcc", "g++", "cc1", "cc1plus"], name: "GCC", ..BUILD },
    Entry { ids: &["clang", "clang++"], name: "Clang", ..BUILD },
    Entry { ids: &["program:go"], name: "Go", ..BUILD },
    Entry { ids: &["program:make"], name: "Make", ..BUILD },
    Entry { ids: &["ninja"], name: "Ninja", ..BUILD },
    Entry { ids: &["gradle", "gradled"], name: "Gradle", ..BUILD },
    Entry { ids: &["mvn"], name: "Maven", ..BUILD },
    Entry { ids: &["npm", "npx"], name: "npm", ..PACKAGES },
    Entry { ids: &["pnpm"], name: "pnpm", ..PACKAGES },
    Entry { ids: &["yarn"], name: "Yarn", ..PACKAGES },
    Entry { ids: &["uv", "uvx"], name: "uv", ..PACKAGES },
    Entry { ids: &["pip"], name: "pip", ..PACKAGES },
    Entry { ids: &["composer"], name: "Composer", ..PACKAGES },
    Entry { ids: &["typescript", "typescript-language-server"], name: "TypeScript", ..CODE_CHECKER },
    Entry { ids: &["rust-analyzer"], name: "rust-analyzer", ..CODE_CHECKER },
    Entry { ids: &["gopls"], name: "gopls", ..CODE_CHECKER },
    Entry { ids: &["clangd"], name: "clangd", ..CODE_CHECKER },
    Entry { ids: &["pyright", "pyright-langserver"], name: "Pyright", ..CODE_CHECKER },
    Entry { ids: &["vite"], name: "Vite", ..WEB_PROJECT },
    Entry { ids: &["program:next", "next-server"], name: "Next.js", ..WEB_PROJECT },
    Entry { ids: &["nuxt", "nuxi"], name: "Nuxt", ..WEB_PROJECT },
    Entry { ids: &["astro"], name: "Astro", ..WEB_PROJECT },
    Entry { ids: &["webpack", "webpack-dev-server"], name: "webpack", ..WEB_PROJECT },
    Entry { ids: &["@angular/cli", "ng"], name: "Angular", ..WEB_PROJECT },
    Entry { ids: &["storybook"], name: "Storybook", ..WEB_PROJECT },
    Entry { ids: &["gunicorn"], name: "Gunicorn", ..WEB_APP },
    Entry { ids: &["uvicorn"], name: "Uvicorn", ..WEB_APP },
    Entry { ids: &["puma"], name: "Puma", ..WEB_APP },
    Entry { ids: &["celery"], name: "Celery", ..BACKGROUND_TASKS },
    Entry { ids: &["sidekiq"], name: "Sidekiq", ..BACKGROUND_TASKS },
    Entry {
        ids: &["artisan"],
        name: "Laravel Artisan",
        en: ("Tasks and server of Laravel", "The task or the server that it runs stops."),
        pt: ("Tarefas e servidor do Laravel", "A tarefa ou o servidor que ele roda deixa de funcionar."),
        es: ("Tareas y servidor de Laravel", "La tarea o el servidor que ejecuta deja de funcionar."),
    },
    Entry {
        ids: &["jupyter", "jupyter-lab", "jupyter-notebook", "ipykernel_launcher"],
        name: "Jupyter",
        en: ("Notebooks of code and text", "The variables of the open notebooks are lost. The files stay."),
        pt: ("Cadernos de código e texto", "As variáveis dos cadernos abertos se perdem. Os arquivos ficam."),
        es: ("Cuadernos de código y texto", "Se pierden las variables de los cuadernos abiertos. Los archivos quedan."),
    },
    Entry {
        ids: &["playwright", "playwright-core", "@playwright/mcp", "@playwright/test", "@playwright/cli"],
        name: "Playwright",
        en: ("Browser used by tests and AI", "The browsers that it opened close, and the task that uses them fails."),
        pt: ("Navegador usado por testes e IA", "Os navegadores que ele abriu fecham, e a tarefa que os usa falha."),
        es: ("Navegador usado por pruebas e IA", "Los navegadores que abrió se cierran y falla la tarea que los usa."),
    },
    Entry { ids: &["postman"], name: "Postman", ..API_TOOL },
    Entry { ids: &["insomnia"], name: "Insomnia", ..API_TOOL },
    Entry { ids: &["ollama"], name: "Ollama", ..AI_MODELS },
    Entry { ids: &["lm-studio"], name: "LM Studio", ..AI_MODELS },
    Entry { ids: &["llama-server"], name: "llama.cpp", ..AI_MODELS },
    Entry { ids: &["vllm", "vllm-openai"], name: "vLLM", ..AI_MODELS },
    Entry {
        ids: &["open-webui"],
        name: "Open WebUI",
        en: ("Conversations with AI models", "The page stops opening. The saved conversations stay."),
        pt: ("Conversas com modelos de IA", "A página para de abrir. As conversas salvas ficam."),
        es: ("Conversaciones con modelos de IA", "La página deja de abrirse. Las conversaciones guardadas quedan."),
    },
    // Servers and containers.
    Entry { ids: &["postgresql", "postgres", "postgis", "pgvector", "timescaledb"], name: "PostgreSQL", ..DATABASE },
    Entry { ids: &["mysql", "mysqld"], name: "MySQL", ..DATABASE },
    Entry { ids: &["mariadb", "mariadbd"], name: "MariaDB", ..DATABASE },
    Entry { ids: &["mongod", "mongodb", "mongo"], name: "MongoDB", ..DATABASE },
    Entry { ids: &["mssql-server", "mcr.microsoft.com/mssql/server"], name: "SQL Server", ..DATABASE },
    Entry { ids: &["clickhouse-server", "clickhouse"], name: "ClickHouse", ..DATABASE },
    Entry { ids: &["influxdb"], name: "InfluxDB", ..DATABASE },
    Entry { ids: &["dbeaver", "dbeavercommunity"], name: "DBeaver", ..DATABASE_TOOL },
    Entry { ids: &["pgadmin"], name: "pgAdmin", ..DATABASE_TOOL },
    Entry { ids: &["phpmyadmin"], name: "phpMyAdmin", ..DATABASE_TOOL },
    Entry { ids: &["adminer"], name: "Adminer", ..DATABASE_TOOL },
    Entry { ids: &["redis-server", "redis"], name: "Redis", ..CACHE },
    Entry { ids: &["valkey-server", "valkey"], name: "Valkey", ..CACHE },
    Entry { ids: &["memcached"], name: "Memcached", ..CACHE },
    Entry { ids: &["nginx", "nginx-proxy", "nginx-proxy-manager"], name: "nginx", ..WEB_SERVER },
    Entry { ids: &["apache2", "apache", "httpd"], name: "Apache", ..WEB_SERVER },
    Entry { ids: &["caddy"], name: "Caddy", ..WEB_SERVER },
    Entry { ids: &["traefik"], name: "Traefik", ..WEB_SERVER },
    Entry { ids: &["haproxy"], name: "HAProxy", ..WEB_SERVER },
    Entry {
        ids: &["php-fpm"],
        name: "PHP-FPM",
        en: ("Runs the PHP of the sites", "Sites made in PHP stop opening until it is back."),
        pt: ("Roda o PHP dos sites", "Os sites feitos em PHP param de abrir até ele voltar."),
        es: ("Ejecuta el PHP de los sitios", "Los sitios hechos en PHP dejan de abrirse hasta que vuelva."),
    },
    Entry { ids: &["rabbitmq-server", "rabbitmq"], name: "RabbitMQ", ..QUEUE },
    Entry { ids: &["kafka", "cp-kafka"], name: "Kafka", ..QUEUE },
    Entry { ids: &["mosquitto", "eclipse-mosquitto"], name: "Mosquitto", ..QUEUE },
    Entry { ids: &["elasticsearch"], name: "Elasticsearch", ..SEARCH_ENGINE },
    Entry { ids: &["opensearch"], name: "OpenSearch", ..SEARCH_ENGINE },
    Entry { ids: &["meilisearch"], name: "Meilisearch", ..SEARCH_ENGINE },
    Entry {
        ids: &["minio"],
        name: "MinIO",
        en: ("Files of other programs", "Programs that keep files in it stop working until it is back."),
        pt: ("Arquivos de outros programas", "Os programas que guardam arquivos nele param até ele voltar."),
        es: ("Archivos de otros programas", "Los programas que guardan archivos en él se detienen hasta que vuelva."),
    },
    Entry { ids: &["grafana", "grafana-server", "grafana-oss"], name: "Grafana", ..MONITORING },
    Entry { ids: &["prometheus"], name: "Prometheus", ..MONITORING },
    Entry { ids: &["netdata"], name: "Netdata", ..MONITORING },
    Entry { ids: &["uptime-kuma"], name: "Uptime Kuma", ..MONITORING },
    Entry { ids: &["n8n"], name: "n8n", ..AUTOMATION },
    Entry { ids: &["home-assistant", "hass"], name: "Home Assistant", ..AUTOMATION },
    Entry { ids: &["jellyfin"], name: "Jellyfin", ..MEDIA_SERVER },
    Entry { ids: &["plexmediaserver", "plex", "pms-docker"], name: "Plex", ..MEDIA_SERVER },
    Entry { ids: &["gitea"], name: "Gitea", ..CODE_HOST },
    Entry { ids: &["forgejo"], name: "Forgejo", ..CODE_HOST },
    Entry { ids: &["gitlab-ce", "gitlab-ee"], name: "GitLab", ..CODE_HOST },
    Entry { ids: &["cloudflared"], name: "Cloudflare Tunnel", ..TUNNEL },
    Entry { ids: &["ngrok"], name: "ngrok", ..TUNNEL },
    Entry { ids: &["mailpit"], name: "Mailpit", ..TEST_MAIL },
    Entry { ids: &["mailhog"], name: "MailHog", ..TEST_MAIL },
    Entry {
        ids: &["pihole", "pihole-ftl", "adguardhome"],
        name: "",
        en: ("Blocks ads on the network", "Devices that depend on it may stop opening sites."),
        pt: ("Bloqueia anúncios na rede", "Os aparelhos que dependem dele podem parar de abrir sites."),
        es: ("Bloquea anuncios en la red", "Los dispositivos que dependen de él pueden dejar de abrir sitios."),
    },
    Entry {
        ids: &["service:docker", "dockerd", "docker-desktop", "com.docker.desktop", "image:docker"],
        name: "Docker",
        en: ("Runs programs in containers", "Every container on this computer stops."),
        pt: ("Roda programas em containers", "Todos os containers deste computador param."),
        es: ("Ejecuta programas en contenedores", "Se detienen todos los contenedores de este equipo."),
    },
    Entry {
        ids: &["docker", "docker-compose"],
        name: "Docker",
        en: ("Command that controls containers", "The command stops. Containers in the background go on."),
        pt: ("Comando que controla containers", "O comando é interrompido. Os containers em segundo plano continuam."),
        es: (
            "Comando que controla contenedores",
            "El comando se interrumpe. Los contenedores en segundo plano siguen.",
        ),
    },
    Entry {
        ids: &["containerd"],
        name: "containerd",
        en: ("Runs the containers of Docker", "No container can be started or stopped until it is back."),
        pt: ("Roda os containers do Docker", "Nenhum container pode ser iniciado ou parado até ele voltar."),
        es: ("Ejecuta contenedores de Docker", "Ningún contenedor se puede iniciar ni detener hasta que vuelva."),
    },
    Entry {
        ids: &["podman"],
        name: "Podman",
        en: ("Runs programs in containers", "The container that it is running stops."),
        pt: ("Roda programas em containers", "O container que ele está rodando é interrompido."),
        es: ("Ejecuta programas en contenedores", "El contenedor que está ejecutando se detiene."),
    },
    Entry {
        ids: &["portainer", "portainer-ce", "portainer-ee"],
        name: "Portainer",
        en: ("Web page for managing containers", "The page stops opening. The containers go on."),
        pt: ("Página para gerenciar containers", "A página para de abrir. Os containers continuam."),
        es: ("Página que administra contenedores", "La página deja de abrirse. Los contenedores siguen."),
    },
    Entry { ids: &["k3s", "k3s-agent"], name: "K3s", ..KUBERNETES },
    Entry { ids: &["kubelet"], name: "Kubernetes", ..KUBERNETES },
    Entry { ids: &["supervisor", "supervisord"], name: "Supervisor", ..KEEPER },
    Entry { ids: &["pm2"], name: "PM2", ..KEEPER },
    // System.
    Entry {
        ids: &["init", "systemd"],
        name: "systemd",
        en: ("Starts the other programs", "Your session or the whole system ends."),
        pt: ("Inicia os outros programas", "A sua sessão ou o sistema inteiro termina."),
        es: ("Inicia los demás programas", "Termina tu sesión o el sistema entero."),
    },
    Entry {
        ids: &["dbus", "dbus-daemon", "dbus-broker"],
        name: "D-Bus",
        en: ("Carries messages between programs", "The desktop stops working, and you have to log in again."),
        pt: (
            "Leva mensagens entre os programas",
            "A área de trabalho para de funcionar, e você precisa entrar de novo.",
        ),
        es: (
            "Lleva mensajes entre los programas",
            "El escritorio deja de funcionar y tienes que iniciar sesión de nuevo.",
        ),
    },
    Entry { ids: &["systemd-journald"], name: "journald", ..LOG },
    Entry { ids: &["rsyslog", "syslog-ng"], name: "rsyslog", ..LOG },
    Entry { ids: &["systemd-oomd"], name: "systemd-oomd", ..MEMORY_GUARD },
    Entry { ids: &["earlyoom"], name: "earlyoom", ..MEMORY_GUARD },
    Entry {
        ids: &["systemd-logind"],
        name: "logind",
        en: ("Login, suspend and power off", "Logging in, suspending and turning off may fail until it is back."),
        pt: ("Login, suspensão e desligamento", "Entrar, suspender e desligar podem falhar até ele voltar."),
        es: ("Inicio de sesión y apagado", "Iniciar sesión, suspender y apagar pueden fallar hasta que vuelva."),
    },
    Entry {
        ids: &["systemd-resolved"],
        name: "systemd-resolved",
        en: ("Finds the address of each site", "Sites stop opening until it is back."),
        pt: ("Encontra o endereço de cada site", "Os sites param de abrir até ele voltar."),
        es: ("Busca la dirección de cada sitio", "Los sitios dejan de abrirse hasta que vuelva."),
    },
    Entry {
        ids: &["systemd-udevd"],
        name: "udev",
        en: ("Recognises plugged in devices", "New devices are not recognised until it is back."),
        pt: ("Reconhece aparelhos conectados", "Os aparelhos novos não são reconhecidos até ele voltar."),
        es: ("Reconoce dispositivos conectados", "Los dispositivos nuevos no se reconocen hasta que vuelva."),
    },
    Entry {
        ids: &["cron", "crond", "cronie", "anacron"],
        name: "cron",
        en: ("Runs tasks at set times", "The scheduled tasks do not run until it is back."),
        pt: ("Executa tarefas com hora marcada", "As tarefas agendadas não rodam até ele voltar."),
        es: ("Ejecuta tareas a horas fijas", "Las tareas programadas no se ejecutan hasta que vuelva."),
    },
    Entry { ids: &["networkmanager"], name: "NetworkManager", ..NETWORK },
    Entry { ids: &["systemd-networkd"], name: "systemd-networkd", ..NETWORK },
    Entry { ids: &["wpa_supplicant"], name: "wpa_supplicant", ..WIFI },
    Entry { ids: &["iwd"], name: "iwd", ..WIFI },
    Entry {
        ids: &["modemmanager"],
        name: "ModemManager",
        en: ("Mobile internet through a modem", "Mobile internet drops until it is back."),
        pt: ("Internet móvel por modem", "A internet móvel cai até ele voltar."),
        es: ("Internet móvil por módem", "El internet móvil se cae hasta que vuelva."),
    },
    Entry {
        ids: &["networkd-dispatcher"],
        name: "",
        en: ("Runs scripts on network changes", "Those scripts do not run until it is back."),
        pt: ("Roda scripts quando a rede muda", "Esses scripts não rodam até ele voltar."),
        es: ("Ejecuta scripts si cambia la red", "Esos scripts no se ejecutan hasta que vuelva."),
    },
    Entry {
        ids: &["avahi-daemon"],
        name: "Avahi",
        en: ("Finds devices on the local network", "Devices of the network may leave the lists until it is back."),
        pt: ("Encontra aparelhos na rede local", "Os aparelhos da rede podem sumir das listas até ele voltar."),
        es: (
            "Encuentra equipos en la red local",
            "Los dispositivos de la red pueden salir de las listas hasta que vuelva.",
        ),
    },
    Entry { ids: &["tailscaled"], name: "Tailscale", ..VPN },
    Entry { ids: &["openvpn", "openvpn-client", "openvpn-server"], name: "OpenVPN", ..VPN },
    Entry { ids: &["zerotier-one"], name: "ZeroTier", ..VPN },
    Entry { ids: &["firewalld"], name: "firewalld", ..FIREWALL },
    Entry { ids: &["fail2ban"], name: "Fail2ban", ..INTRUDERS },
    Entry { ids: &["crowdsec"], name: "CrowdSec", ..INTRUDERS },
    Entry {
        ids: &["service:ssh", "sshd"],
        name: "SSH",
        en: ("Terminal access to this computer", "No new connection gets in until it is back. The open ones go on."),
        pt: ("Acesso a esta máquina por terminal", "Nenhuma conexão nova entra até ele voltar. As abertas continuam."),
        es: (
            "Acceso a este equipo por terminal",
            "No entra ninguna conexión nueva hasta que vuelva. Las abiertas siguen.",
        ),
    },
    Entry {
        ids: &["ssh"],
        name: "SSH",
        en: ("Terminal on another computer", "The remote session ends."),
        pt: ("Terminal em outro computador", "A sessão remota termina."),
        es: ("Terminal en otro equipo", "La sesión remota termina."),
    },
    Entry {
        ids: &["smbd", "nmbd", "smb"],
        name: "Samba",
        en: ("Shared folders on the network", "The shared folders stop opening on the other computers."),
        pt: ("Pastas compartilhadas na rede", "As pastas compartilhadas param de abrir nos outros computadores."),
        es: ("Carpetas compartidas en la red", "Las carpetas compartidas dejan de abrirse en los otros equipos."),
    },
    Entry {
        ids: &["bluetooth"],
        name: "Bluetooth",
        en: ("Headphones, keyboards and mice", "The Bluetooth devices disconnect."),
        pt: ("Fones, teclados e mouses sem fio", "Os aparelhos Bluetooth desconectam."),
        es: ("Auriculares, teclados y ratones", "Los dispositivos Bluetooth se desconectan."),
    },
    Entry { ids: &["cups"], name: "CUPS", ..PRINTING },
    Entry { ids: &["cups-browsed"], name: "", ..PRINTING },
    Entry {
        ids: &["colord"],
        name: "",
        en: ("Colours of the screen and printer", "Colour profiles cannot be changed until it is back."),
        pt: ("Cores da tela e da impressora", "Os perfis de cor não podem ser trocados até ele voltar."),
        es: ("Colores de pantalla e impresora", "Los perfiles de color no se pueden cambiar hasta que vuelva."),
    },
    Entry { ids: &["chrony", "chronyd"], name: "chrony", ..CLOCK },
    Entry { ids: &["systemd-timesyncd"], name: "systemd-timesyncd", ..CLOCK },
    Entry { ids: &["ntp", "ntpd", "ntpsec"], name: "NTP", ..CLOCK },
    Entry { ids: &["gpg-agent"], name: "", ..KEYS },
    Entry { ids: &["ssh-agent", "gcr-ssh-agent"], name: "", ..KEYS },
    Entry { ids: &["gnome-keyring-daemon", "gnome-keyring"], name: "GNOME Keyring", ..KEYRING },
    Entry { ids: &["kwalletd", "plasma-kwalletd"], name: "KWallet", ..KEYRING },
    Entry {
        ids: &["polkit", "polkitd"],
        name: "polkit",
        en: ("Password for protected tasks", "What needs permission fails until it is back."),
        pt: ("Pede senha para tarefas protegidas", "O que precisa de permissão falha até ele voltar."),
        es: ("Contraseña para tareas protegidas", "Lo que necesita permiso falla hasta que vuelva."),
    },
    Entry {
        ids: &["accounts-daemon"],
        name: "",
        en: ("Users of this computer", "Names and pictures of users may leave the login screen."),
        pt: ("Usuários deste computador", "Os nomes e as fotos dos usuários podem sumir da tela de login."),
        es: ("Usuarios de este equipo", "Los nombres y fotos pueden desaparecer de la pantalla de inicio."),
    },
    Entry {
        ids: &["snapd"],
        name: "Snap",
        en: ("Installs and updates Snap programs", "Snap programs are not installed or updated until it is back."),
        pt: (
            "Instala e atualiza programas Snap",
            "Os programas Snap não são instalados nem atualizados até ele voltar.",
        ),
        es: ("Instala y actualiza programas Snap", "Los programas Snap no se instalan ni actualizan hasta que vuelva."),
    },
    Entry {
        ids: &["unattended-upgrades"],
        name: "",
        en: ("Automatic security updates", "Security updates wait until it is back."),
        pt: ("Atualizações de segurança", "As atualizações de segurança esperam até ele voltar."),
        es: ("Actualizaciones de seguridad", "Las actualizaciones de seguridad esperan hasta que vuelva."),
    },
    Entry { ids: &["packagekit"], name: "PackageKit", ..INSTALLER },
    Entry { ids: &["apt", "apt-get", "dpkg"], name: "APT", ..INSTALLER },
    Entry { ids: &["dnf"], name: "DNF", ..INSTALLER },
    Entry { ids: &["pacman"], name: "pacman", ..INSTALLER },
    Entry { ids: &["flatpak", "flatpak-system-helper"], name: "Flatpak", ..INSTALLER },
    Entry { ids: &["update-notifier"], name: "Update Notifier", ..UPDATE_NOTICE },
    Entry { ids: &["firmware-notifier"], name: "Firmware Notifier", ..UPDATE_NOTICE },
    Entry { ids: &["snapd-desktop-integration"], name: "Snap Notifier", ..UPDATE_NOTICE },
    Entry {
        ids: &["fwupd"],
        name: "fwupd",
        en: ("Updates the firmware of devices", "Nothing changes: it starts again when it is needed."),
        pt: ("Atualiza o firmware dos aparelhos", "Nada muda: ele volta sozinho quando for preciso."),
        es: ("Actualiza el firmware", "No cambia nada: vuelve solo cuando hace falta."),
    },
    Entry {
        ids: &["udisks2"],
        name: "UDisks",
        en: ("Opens disks and USB drives", "New USB drives do not open until it is back."),
        pt: ("Abre discos e pen drives", "Os pen drives novos não abrem até ele voltar."),
        es: ("Abre discos y memorias USB", "Las memorias USB nuevas no se abren hasta que vuelva."),
    },
    Entry {
        ids: &["smartd", "smartmontools"],
        name: "",
        en: ("Watches the health of the disks", "A failing disk gives no warning until it is back."),
        pt: ("Acompanha a saúde dos discos", "Um disco com defeito não gera aviso até ele voltar."),
        es: ("Vigila la salud de los discos", "Un disco con fallos no avisa hasta que vuelva."),
    },
    Entry {
        ids: &["multipathd"],
        name: "",
        en: ("Extra paths to the disks", "Nothing changes on a computer without that kind of disk."),
        pt: ("Caminhos extras até os discos", "Nada muda em um computador sem esse tipo de disco."),
        es: ("Caminos extra a los discos", "No cambia nada en un equipo sin ese tipo de disco."),
    },
    Entry {
        ids: &["upower"],
        name: "UPower",
        en: ("Watches the battery", "The battery level is not updated until it is back."),
        pt: ("Acompanha a bateria", "O nível da bateria não é atualizado até ele voltar."),
        es: ("Vigila la batería", "El nivel de la batería no se actualiza hasta que vuelva."),
    },
    Entry { ids: &["power-profiles-daemon"], name: "", ..POWER },
    Entry { ids: &["tuned"], name: "TuneD", ..POWER },
    Entry {
        ids: &["thermald"],
        name: "",
        en: ("Protects the processor from heat", "The processor is left with its own protection only."),
        pt: ("Protege o processador do calor", "O processador fica só com a proteção dele mesmo."),
        es: ("Protege el procesador del calor", "El procesador se queda solo con su propia protección."),
    },
    Entry {
        ids: &["irqbalance"],
        name: "",
        en: ("Shares work among the cores", "Nothing that you notice on a personal computer."),
        pt: ("Divide trabalho entre os núcleos", "Nada que se perceba em um computador pessoal."),
        es: ("Reparte trabajo entre los núcleos", "Nada que se note en un equipo personal."),
    },
    Entry {
        ids: &["switcheroo-control"],
        name: "",
        en: (
            "Use of the second graphics card",
            "The option of the second graphics card leaves the menus until it is back.",
        ),
        pt: ("Uso da segunda placa de vídeo", "A opção de usar a segunda placa some dos menus até ele voltar."),
        es: (
            "Uso de la segunda tarjeta gráfica",
            "La opción de la segunda tarjeta sale de los menús hasta que vuelva.",
        ),
    },
    Entry {
        ids: &["nvidia-persistenced"],
        name: "",
        en: ("Keeps the NVIDIA card ready", "The card takes a little longer to start working."),
        pt: ("Deixa a placa NVIDIA pronta", "A placa demora um pouco mais para começar a trabalhar."),
        es: ("Mantiene lista la tarjeta NVIDIA", "La tarjeta tarda un poco más en empezar a trabajar."),
    },
    Entry {
        ids: &["uuidd"],
        name: "",
        en: ("Unique numbers for programs", "Nothing changes: it starts again when it is needed."),
        pt: ("Números únicos para os programas", "Nada muda: ele volta sozinho quando for preciso."),
        es: ("Números únicos para los programas", "No cambia nada: vuelve solo cuando hace falta."),
    },
    Entry { ids: &["kerneloops", "apport", "whoopsie", "abrtd"], name: "", ..CRASH_REPORT },
    Entry {
        ids: &["libvirtd", "virtqemud"],
        name: "libvirt",
        en: ("Manages virtual machines", "None can be turned on or off until it is back. The open ones go on."),
        pt: (
            "Gerencia máquinas virtuais",
            "Nenhuma pode ser ligada ou desligada até ele voltar. As abertas continuam.",
        ),
        es: (
            "Administra máquinas virtuales",
            "Ninguna se puede encender ni apagar hasta que vuelva. Las abiertas siguen.",
        ),
    },
    Entry {
        ids: &["geoclue"],
        name: "GeoClue",
        en: ("Tells programs where you are", "Programs do not know the location until it is back."),
        pt: ("Diz aos programas onde você está", "Os programas ficam sem a localização até ele voltar."),
        es: ("Dice a los programas dónde estás", "Los programas no conocen la ubicación hasta que vuelva."),
    },
    // Desktop.
    Entry { ids: &["gdm"], name: "GDM", ..LOGIN_SCREEN },
    Entry { ids: &["sddm"], name: "SDDM", ..LOGIN_SCREEN },
    Entry { ids: &["lightdm"], name: "LightDM", ..LOGIN_SCREEN },
    Entry { ids: &["lxdm", "lxdm-binary"], name: "LXDM", ..LOGIN_SCREEN },
    Entry { ids: &["greetd"], name: "greetd", ..LOGIN_SCREEN },
    Entry { ids: &["ly", "ly-dm"], name: "Ly", ..LOGIN_SCREEN },
    Entry { ids: &["org.gnome.shell", "gnome-shell"], name: "GNOME Shell", ..DESKTOP },
    Entry { ids: &["plasmashell", "plasma-plasmashell"], name: "KDE Plasma", ..DESKTOP },
    Entry { ids: &["cinnamon"], name: "Cinnamon", ..DESKTOP },
    Entry { ids: &["kwin_x11", "kwin_wayland", "plasma-kwin_x11", "plasma-kwin_wayland"], name: "KWin", ..WINDOWS },
    Entry { ids: &["hyprland"], name: "Hyprland", ..WINDOWS },
    Entry { ids: &["sway"], name: "Sway", ..WINDOWS },
    Entry { ids: &["niri"], name: "niri", ..WINDOWS },
    Entry { ids: &["i3"], name: "i3", ..WINDOWS },
    Entry { ids: &["cosmic-comp"], name: "COSMIC", ..WINDOWS },
    Entry { ids: &["labwc"], name: "labwc", ..WINDOWS },
    Entry { ids: &["program:river"], name: "river", ..WINDOWS },
    Entry { ids: &["wayfire"], name: "Wayfire", ..WINDOWS },
    Entry { ids: &["weston"], name: "Weston", ..WINDOWS },
    Entry { ids: &["xfwm4"], name: "Xfwm", ..WINDOWS },
    Entry { ids: &["marco"], name: "Marco", ..WINDOWS },
    Entry { ids: &["metacity"], name: "Metacity", ..WINDOWS },
    Entry { ids: &["budgie-wm"], name: "Budgie WM", ..WINDOWS },
    Entry { ids: &["enlightenment"], name: "Enlightenment", ..WINDOWS },
    Entry { ids: &["openbox"], name: "Openbox", ..WINDOWS },
    Entry { ids: &["fluxbox"], name: "Fluxbox", ..WINDOWS },
    Entry { ids: &["icewm"], name: "IceWM", ..WINDOWS },
    Entry { ids: &["jwm"], name: "JWM", ..WINDOWS },
    Entry { ids: &["bspwm"], name: "bspwm", ..WINDOWS },
    Entry { ids: &["program:awesome"], name: "awesome", ..WINDOWS },
    Entry { ids: &["qtile"], name: "Qtile", ..WINDOWS },
    Entry { ids: &["herbstluftwm"], name: "herbstluftwm", ..WINDOWS },
    Entry { ids: &["dwm"], name: "dwm", ..WINDOWS },
    Entry { ids: &["xmonad", "xmonad-x86_64-linux"], name: "xmonad", ..WINDOWS },
    Entry { ids: &["xfce4-panel"], name: "Xfce Panel", ..BAR },
    Entry { ids: &["lxqt-panel"], name: "LXQt Panel", ..BAR },
    Entry { ids: &["lxpanel"], name: "LXPanel", ..BAR },
    Entry { ids: &["mate-panel"], name: "MATE Panel", ..BAR },
    Entry { ids: &["budgie-panel"], name: "Budgie Panel", ..BAR },
    Entry { ids: &["cosmic-panel"], name: "COSMIC Panel", ..BAR },
    Entry { ids: &["waybar"], name: "Waybar", ..BAR },
    Entry { ids: &["polybar"], name: "Polybar", ..BAR },
    Entry { ids: &["i3bar", "swaybar", "xmobar", "tint2", "ironbar", "nwg-panel", "eww"], name: "", ..BAR },
    Entry { ids: &["quickshell", "program:qs"], name: "Quickshell", ..BAR },
    Entry { ids: &["plank"], name: "Plank", ..DOCK },
    Entry { ids: &["cairo-dock"], name: "Cairo-Dock", ..DOCK },
    Entry { ids: &["nwg-dock", "nwg-dock-hyprland"], name: "", ..DOCK },
    Entry { ids: &["xfdesktop"], name: "Xfce Desktop", ..DESKTOP_ICONS },
    Entry { ids: &["nemo-desktop"], name: "Nemo Desktop", ..DESKTOP_ICONS },
    Entry { ids: &["cosmic-files-applet"], name: "COSMIC Desktop", ..DESKTOP_ICONS },
    Entry { ids: &["org.buddiesofbudgie.budgie-desktop-view"], name: "Budgie Desktop View", ..DESKTOP_ICONS },
    Entry { ids: &["swaybg", "hyprpaper", "swww-daemon", "awww-daemon"], name: "", ..WALLPAPER },
    Entry { ids: &["cosmic-bg"], name: "COSMIC Background", ..WALLPAPER },
    Entry { ids: &["variety"], name: "Variety", ..WALLPAPER },
    Entry { ids: &["dunst"], name: "Dunst", ..NOTIFICATIONS },
    Entry { ids: &["program:mako", "service:mako"], name: "mako", ..NOTIFICATIONS },
    Entry { ids: &["swaync"], name: "SwayNC", ..NOTIFICATIONS },
    Entry { ids: &["xfce4-notifyd"], name: "Xfce Notifications", ..NOTIFICATIONS },
    Entry { ids: &["lxqt-notificationd"], name: "LXQt Notifications", ..NOTIFICATIONS },
    Entry { ids: &["mate-notification-daemon"], name: "MATE Notifications", ..NOTIFICATIONS },
    Entry { ids: &["cosmic-notifications"], name: "COSMIC Notifications", ..NOTIFICATIONS },
    Entry { ids: &["rofi"], name: "Rofi", ..LAUNCHER },
    Entry { ids: &["wofi", "fuzzel", "tofi", "dmenu", "bemenu", "hyprlauncher"], name: "", ..LAUNCHER },
    Entry { ids: &["ulauncher"], name: "Ulauncher", ..LAUNCHER },
    Entry { ids: &["program:albert", "desktop:albert"], name: "Albert", ..LAUNCHER },
    Entry { ids: &["krunner", "plasma-krunner"], name: "KRunner", ..LAUNCHER },
    Entry { ids: &["lxqt-runner"], name: "LXQt Runner", ..LAUNCHER },
    Entry { ids: &["cosmic-launcher"], name: "COSMIC Launcher", ..LAUNCHER },
    Entry { ids: &["cosmic-app-library"], name: "COSMIC Applications", ..LAUNCHER },
    Entry { ids: &["swayidle", "hypridle", "xss-lock", "xautolock", "light-locker"], name: "", ..IDLE },
    Entry { ids: &["xscreensaver"], name: "XScreenSaver", ..IDLE },
    Entry { ids: &["xfce4-screensaver"], name: "Xfce Screensaver", ..IDLE },
    Entry { ids: &["mate-screensaver"], name: "MATE Screensaver", ..IDLE },
    Entry { ids: &["cinnamon-screensaver", "cinnamon-screensaver-main.py"], name: "Cinnamon Screensaver", ..IDLE },
    Entry { ids: &["cosmic-idle"], name: "COSMIC Idle", ..IDLE },
    Entry { ids: &["swaylock", "hyprlock"], name: "", ..LOCK },
    Entry {
        ids: &["i3lock"],
        name: "",
        en: ("Locks the screen", "The screen is no longer locked."),
        pt: ("Bloqueia a tela", "A tela deixa de ficar bloqueada."),
        es: ("Bloquea la pantalla", "La pantalla deja de estar bloqueada."),
    },
    Entry { ids: &["picom", "compton"], name: "", ..EFFECTS },
    Entry { ids: &["sxhkd", "xbindkeys", "swhkd"], name: "", ..SHORTCUTS },
    Entry { ids: &["lxqt-globalkeysd"], name: "LXQt Shortcuts", ..SHORTCUTS },
    Entry { ids: &["redshift", "redshift-gtk"], name: "Redshift", ..NIGHT_LIGHT },
    Entry { ids: &["gammastep", "gammastep-indicator"], name: "Gammastep", ..NIGHT_LIGHT },
    Entry { ids: &["wlsunset", "hyprsunset"], name: "", ..NIGHT_LIGHT },
    Entry { ids: &["copyq"], name: "CopyQ", ..CLIPBOARD },
    Entry { ids: &["xfce4-clipman"], name: "Clipman", ..CLIPBOARD },
    Entry { ids: &["gpaste-daemon"], name: "GPaste", ..CLIPBOARD },
    Entry { ids: &["clipit", "parcellite", "diodon", "wl-paste"], name: "", ..CLIPBOARD },
    Entry { ids: &["polkit-gnome-authentication-agent-1"], name: "GNOME Polkit Agent", ..ADMIN_PASSWORD },
    Entry { ids: &["polkit-mate-authentication-agent-1"], name: "MATE Polkit Agent", ..ADMIN_PASSWORD },
    Entry {
        ids: &["polkit-kde-authentication-agent-1", "plasma-polkit-agent"],
        name: "KDE Polkit Agent",
        ..ADMIN_PASSWORD
    },
    Entry { ids: &["lxqt-policykit-agent"], name: "LXQt Polkit Agent", ..ADMIN_PASSWORD },
    Entry { ids: &["lxpolkit", "hyprpolkitagent", "xfce-polkit"], name: "", ..ADMIN_PASSWORD },
    Entry { ids: &["xfsettingsd"], name: "Xfce Settings", ..DESKTOP_SETTINGS },
    Entry { ids: &["mate-settings-daemon"], name: "MATE Settings", ..DESKTOP_SETTINGS },
    Entry { ids: &["lxsettings-daemon"], name: "LXDE Settings", ..DESKTOP_SETTINGS },
    Entry { ids: &["cosmic-settings-daemon"], name: "COSMIC Settings", ..DESKTOP_SETTINGS },
    Entry { ids: &["xsettingsd"], name: "", ..DESKTOP_SETTINGS },
    Entry { ids: &["xfce4-power-manager"], name: "Xfce Power Manager", ..DESKTOP_POWER },
    Entry { ids: &["mate-power-manager"], name: "MATE Power Manager", ..DESKTOP_POWER },
    Entry { ids: &["lxqt-powermanagement"], name: "LXQt Power Management", ..DESKTOP_POWER },
    Entry { ids: &["flameshot"], name: "Flameshot", ..SCREENSHOTS },
    Entry { ids: &["ksnip"], name: "ksnip", ..SCREENSHOTS },
    Entry { ids: &["program:shutter", "desktop:shutter"], name: "Shutter", ..SCREENSHOTS },
    Entry { ids: &["volumeicon", "pasystray", "mate-volume-control-status-icon"], name: "", ..VOLUME_ICON },
    Entry {
        ids: &["nm-applet"],
        name: "",
        en: ("Network icon and its passwords", "The icon disappears. The network stays connected."),
        pt: ("Ícone da rede e senhas do Wi-Fi", "O ícone some. A rede continua conectada."),
        es: ("Icono de red y claves del Wi-Fi", "El icono desaparece. La red sigue conectada."),
    },
    Entry {
        ids: &["blueman-applet", "blueman-tray"],
        name: "",
        en: ("Bluetooth icon", "The icon disappears. The devices stay connected."),
        pt: ("Ícone do Bluetooth", "O ícone some. Os aparelhos continuam conectados."),
        es: ("Icono de Bluetooth", "El icono desaparece. Los dispositivos siguen conectados."),
    },
    Entry {
        ids: &["udiskie"],
        name: "udiskie",
        en: ("Opens USB drives by itself", "USB drives no longer open by themselves."),
        pt: ("Abre pen drives sozinho", "Os pen drives deixam de abrir sozinhos."),
        es: ("Abre las memorias USB solo", "Las memorias USB ya no se abren solas."),
    },
    Entry {
        ids: &["kanshi"],
        name: "kanshi",
        en: ("Sets up the monitors", "The monitors stay as they are when you connect another one."),
        pt: ("Organiza os monitores", "Os monitores ficam como estão quando você ligar outro."),
        es: ("Organiza los monitores", "Los monitores quedan como están cuando conectes otro."),
    },
    Entry {
        ids: &["conky"],
        name: "Conky",
        en: ("System numbers on the desktop", "The numbers disappear until you open it again."),
        pt: ("Números do sistema na tela", "Os números somem até você abrir de novo."),
        es: ("Datos del sistema en pantalla", "Los datos desaparecen hasta que lo abras de nuevo."),
    },
    Entry {
        ids: &["unclutter"],
        name: "",
        en: ("Hides the mouse when it is still", "The mouse pointer is always visible."),
        pt: ("Esconde o mouse parado", "O ponteiro do mouse fica sempre visível."),
        es: ("Oculta el ratón si no se mueve", "El puntero del ratón queda siempre visible."),
    },
    Entry {
        ids: &["cinnamon-launcher"],
        name: "Cinnamon Launcher",
        en: ("Opens Cinnamon again if it fails", "Cinnamon no longer comes back by itself."),
        pt: ("Reabre o Cinnamon se ele falhar", "O Cinnamon deixa de voltar sozinho."),
        es: ("Reabre Cinnamon si falla", "Cinnamon ya no vuelve solo."),
    },
    Entry {
        ids: &["wnck-applet", "clock-applet", "notification-area-applet"],
        name: "",
        en: ("Part of the MATE bar", "This part of the bar disappears, and MATE asks whether to open it again."),
        pt: ("Parte da barra do MATE", "Essa parte da barra some, e o MATE pergunta se deve abrir de novo."),
        es: (
            "Parte de la barra de MATE",
            "Esta parte de la barra desaparece, y MATE pregunta si debe abrirla de nuevo.",
        ),
    },
    Entry { ids: &["budgie-daemon"], name: "Budgie Daemon", ..DESKTOP_PART },
    Entry { ids: &["gjs", "gjs-console"], name: "", ..DESKTOP_PART },
    Entry { ids: &["cosmic-osd", "cosmic-workspaces", "swayosd-server", "xapp-sn-watcher"], name: "", ..DESKTOP_PART },
    Entry {
        ids: &["xorg"],
        name: "Xorg",
        en: ("Draws everything on the screen", "Your session ends, and the open programs close."),
        pt: ("Desenha tudo o que aparece na tela", "A sua sessão termina, e os programas abertos fecham."),
        es: ("Dibuja todo lo que hay en pantalla", "Tu sesión termina y los programas abiertos se cierran."),
    },
    Entry {
        ids: &["xwayland"],
        name: "Xwayland",
        en: ("Shows older programs (X11)", "The older programs that are open close."),
        pt: ("Mostra programas antigos (X11)", "Os programas antigos que estão abertos fecham."),
        es: ("Muestra programas antiguos (X11)", "Los programas antiguos que están abiertos se cierran."),
    },
    Entry {
        ids: &["gnome-session-manager", "gnome-session-monitor", "gnome-session-binary", "gnome-session"],
        name: "GNOME Session",
        ..SESSION
    },
    Entry { ids: &["ksmserver", "plasma-ksmserver"], name: "Plasma Session", ..SESSION },
    Entry { ids: &["xfce4-session"], name: "Xfce Session", ..SESSION },
    Entry { ids: &["lxqt-session"], name: "LXQt Session", ..SESSION },
    Entry { ids: &["lxsession"], name: "LXSession", ..SESSION },
    Entry { ids: &["mate-session"], name: "MATE Session", ..SESSION },
    Entry { ids: &["cinnamon-session", "cinnamon-session-binary"], name: "Cinnamon Session", ..SESSION },
    Entry { ids: &["budgie-session", "budgie-session-binary"], name: "Budgie Session", ..SESSION },
    Entry { ids: &["cosmic-session"], name: "COSMIC Session", ..SESSION },
    Entry { ids: &["icewm-session"], name: "IceWM Session", ..SESSION },
    Entry {
        ids: &[
            "org.gnome.settingsdaemon.a11ysettings",
            "org.gnome.settingsdaemon.color",
            "org.gnome.settingsdaemon.datetime",
            "org.gnome.settingsdaemon.diskutilitynotify",
            "org.gnome.settingsdaemon.housekeeping",
            "org.gnome.settingsdaemon.keyboard",
            "org.gnome.settingsdaemon.mediakeys",
            "org.gnome.settingsdaemon.power",
            "org.gnome.settingsdaemon.printnotifications",
            "org.gnome.settingsdaemon.rfkill",
            "org.gnome.settingsdaemon.screensaverproxy",
            "org.gnome.settingsdaemon.sharing",
            "org.gnome.settingsdaemon.smartcard",
            "org.gnome.settingsdaemon.sound",
            "org.gnome.settingsdaemon.wacom",
            "org.gnome.settingsdaemon.xsettings",
            // Without a unit of systemd.
            "gsd-a11y-settings",
            "gsd-color",
            "gsd-datetime",
            "gsd-housekeeping",
            "gsd-keyboard",
            "gsd-media-keys",
            "gsd-power",
            "gsd-print-notifications",
            "gsd-printer",
            "gsd-rfkill",
            "gsd-screensaver-proxy",
            "gsd-sharing",
            "gsd-smartcard",
            "gsd-sound",
            "gsd-usb-protection",
            "gsd-wacom",
            "gsd-wwan",
            "gsd-xsettings",
        ],
        name: "",
        en: ("Part of the GNOME settings", "This part of the settings stops working until you log in again."),
        pt: ("Parte dos ajustes do GNOME", "Essa parte dos ajustes para de funcionar até você entrar de novo."),
        es: (
            "Parte de los ajustes de GNOME",
            "Esta parte de los ajustes deja de funcionar hasta que inicies sesión de nuevo.",
        ),
    },
    Entry {
        ids: &[
            "csd-a11y-settings",
            "csd-background",
            "csd-clipboard",
            "csd-color",
            "csd-housekeeping",
            "csd-keyboard",
            "csd-media-keys",
            "csd-power",
            "csd-print-notifications",
            "csd-printer",
            "csd-screensaver-proxy",
            "csd-settings-remap",
            "csd-smartcard",
            "csd-wacom",
            "csd-xsettings",
        ],
        name: "",
        ..CINNAMON_SETTINGS
    },
    // Its menu entry says "Files".
    Entry { ids: &["csd-automount"], name: "csd-automount", ..CINNAMON_SETTINGS },
    Entry { ids: &["org.freedesktop.ibus.session.gnome", "ibus", "ibus-daemon"], name: "IBus", ..TYPING },
    Entry { ids: &["ibus-portal"], name: "", ..TYPING },
    Entry { ids: &["fcitx"], name: "Fcitx", ..TYPING },
    Entry { ids: &["xdg-desktop-portal"], name: "Desktop Portal", ..PORTAL },
    Entry { ids: &["xdg-desktop-portal-gnome"], name: "GNOME Portal", ..PORTAL },
    Entry { ids: &["xdg-desktop-portal-gtk"], name: "GTK Portal", ..PORTAL },
    Entry { ids: &["xdg-desktop-portal-kde", "plasma-xdg-desktop-portal-kde"], name: "KDE Portal", ..PORTAL },
    Entry { ids: &["xdg-desktop-portal-hyprland"], name: "Hyprland Portal", ..PORTAL },
    Entry { ids: &["xdg-desktop-portal-wlr"], name: "wlroots Portal", ..PORTAL },
    Entry { ids: &["xdg-desktop-portal-lxqt"], name: "LXQt Portal", ..PORTAL },
    Entry { ids: &["xdg-desktop-portal-xapp"], name: "Xapp Portal", ..PORTAL },
    Entry { ids: &["xdg-desktop-portal-cosmic"], name: "COSMIC Portal", ..PORTAL },
    Entry { ids: &["xdg-document-portal", "xdg-permission-store"], name: "", ..PORTAL },
    Entry { ids: &["pipewire"], name: "PipeWire", ..SOUND },
    Entry { ids: &["pipewire-pulse"], name: "PipeWire Pulse", ..SOUND },
    Entry { ids: &["filter-chain"], name: "PipeWire Filters", ..SOUND },
    Entry { ids: &["wireplumber"], name: "WirePlumber", ..SOUND },
    Entry { ids: &["pulseaudio"], name: "PulseAudio", ..SOUND },
    Entry {
        ids: &["rtkit-daemon"],
        name: "",
        en: ("Gives priority to sound", "Sound may crackle when the computer is busy."),
        pt: ("Dá prioridade ao som", "O som pode falhar quando o computador está ocupado."),
        es: ("Da prioridad al sonido", "El sonido puede cortarse cuando el equipo está ocupado."),
    },
    Entry {
        ids: &["tracker-miner-fs", "tracker-miner-fs-3", "localsearch", "localsearch-3"],
        name: "GNOME Search",
        ..FILE_SEARCH
    },
    Entry { ids: &["baloo_file", "kde-baloo"], name: "Baloo", ..FILE_SEARCH },
    Entry {
        ids: &[
            "gvfs-daemon",
            "gvfsd",
            "gvfsd-metadata",
            "gvfs-metadata",
            "gvfs-afc-volume-monitor",
            "gvfs-goa-volume-monitor",
            "gvfs-gphoto2-volume-monitor",
            "gvfs-mtp-volume-monitor",
            "gvfs-udisks2-volume-monitor",
        ],
        name: "",
        en: ("Trash, phones and network folders", "They leave the file manager until it is back."),
        pt: (
            "Lixeira, celular e pastas de rede",
            "A lixeira e os celulares somem do gerenciador de arquivos até ele voltar.",
        ),
        es: ("Papelera y carpetas de red", "Desaparecen del gestor de archivos hasta que vuelva."),
    },
    Entry {
        ids: &["dconf", "dconf-service"],
        name: "dconf",
        en: ("Keeps the settings of the programs", "New settings are not saved until it is back."),
        pt: ("Guarda os ajustes dos programas", "Os ajustes novos não são salvos até ele voltar."),
        es: ("Guarda ajustes de los programas", "Los ajustes nuevos no se guardan hasta que vuelva."),
    },
    Entry {
        ids: &["xfconfd"],
        name: "",
        en: ("Keeps the settings of Xfce", "New settings are not saved until it is back."),
        pt: ("Guarda os ajustes do Xfce", "Os ajustes novos não são salvos até ele voltar."),
        es: ("Guarda los ajustes de Xfce", "Los ajustes nuevos no se guardan hasta que vuelva."),
    },
    Entry {
        ids: &["tumblerd"],
        name: "",
        en: ("Previews of your files", "New files show an icon in place of the preview until it is back."),
        pt: (
            "Miniaturas dos seus arquivos",
            "Arquivos novos aparecem com um ícone no lugar da miniatura até ele voltar.",
        ),
        es: (
            "Miniaturas de tus archivos",
            "Los archivos nuevos muestran un icono en lugar de la miniatura hasta que vuelva.",
        ),
    },
    Entry {
        ids: &["bamfdaemon"],
        name: "",
        en: ("Tells which windows are open", "Some bars do not show what is open until it is back."),
        pt: ("Diz quais janelas estão abertas", "Algumas barras não mostram o que está aberto até ele voltar."),
        es: ("Dice qué ventanas están abiertas", "Algunas barras no muestran lo que está abierto hasta que vuelva."),
    },
    Entry {
        ids: &["at-spi-dbus-bus", "at-spi-bus-launcher", "at-spi2-registryd"],
        name: "",
        en: ("Screen readers and magnifiers", "Screen readers stop working until you log in again."),
        pt: ("Leitores de tela e lupas", "Os leitores de tela param de funcionar até você entrar de novo."),
        es: (
            "Lectores de pantalla y lupas",
            "Los lectores de pantalla dejan de funcionar hasta que inicies sesión de nuevo.",
        ),
    },
    Entry {
        ids: &[
            "evolution-source-registry",
            "evolution-calendar-factory",
            "evolution-addressbook-factory",
            "gnome-shell-calendar-server",
            "cinnamon-calendar-server.py",
        ],
        name: "",
        en: ("Calendar and contacts", "They are not updated until it is back."),
        pt: ("Agenda e contatos", "A agenda e os contatos não são atualizados até ele voltar."),
        es: ("Agenda y contactos", "No se actualizan hasta que vuelva."),
    },
    Entry {
        ids: &["org.gnome.evolution-alarm-notify", "evolution-alarm-notify"],
        name: "",
        en: ("Reminders of your calendar", "The reminders stop until you log in again."),
        pt: ("Lembretes da sua agenda", "Os lembretes param até você entrar de novo na sessão."),
        es: ("Recordatorios de tu agenda", "Los recordatorios se detienen hasta que inicies sesión de nuevo."),
    },
    Entry {
        ids: &["goa-identity-service"],
        name: "",
        en: ("Signs in to your online accounts", "The accounts of your work or school may ask for the password again."),
        pt: ("Entra nas suas contas online", "As contas do trabalho ou da escola podem pedir a senha de novo."),
        es: ("Inicia sesión en tus cuentas", "Las cuentas del trabajo o de la escuela pueden pedir la clave de nuevo."),
    },
    Entry {
        ids: &["onlineaccounts", "goa-daemon"],
        name: "GNOME Online Accounts",
        en: ("Your online accounts", "The calendar and files of those accounts stop until it is back."),
        pt: ("As suas contas online", "A agenda e os arquivos dessas contas param até ele voltar."),
        es: ("Tus cuentas en línea", "La agenda y los archivos de esas cuentas se detienen hasta que vuelva."),
    },
    Entry { ids: &["kdeconnectd", "org.kde.kdeconnect"], name: "KDE Connect", ..PHONE },
    Entry { ids: &["gsconnect"], name: "GSConnect", ..PHONE },
    Entry {
        ids: &["telltop"],
        name: "telltop",
        en: ("The program you are looking at", "This screen closes."),
        pt: ("O programa que você está vendo", "Esta tela fecha."),
        es: ("El programa que estás viendo", "Esta pantalla se cierra."),
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::VITAL;
    use crate::group::DESKTOPS;

    fn name(id: &str) -> Option<String> {
        find(id, Text::of("en")).map(|label| label.name)
    }

    #[test]
    fn a_program_is_found_by_the_names_that_systems_give_it() {
        for (id, wanted) in [
            ("service:postgresql@18-main", "PostgreSQL 18-main"),
            ("service:php8.5-fpm", "PHP-FPM 8.5"),
            ("user-service:localsearch-3", "GNOME Search"),
            ("program:python3.12", "Python 3.12"),
            ("program:gcc-13", "GCC 13"),
            ("desktop:gimp-3.0", "GIMP 3.0"),
            ("user-service:tracker-miner-fs-3", "GNOME Search"),
            ("service:redis-server@6380", "Redis 6380"),
            // The instance says nothing to people when it is not a number.
            ("user-service:org.gnome.Shell@x11", "GNOME Shell"),
            ("user-service:gnome-session-manager@ubuntu", "GNOME Session"),
            ("desktop:com.google.Chrome", "Google Chrome"),
            ("desktop:org.telegram.desktop", "Telegram"),
            ("user-service:dbus-:1.2-org.gnome.OnlineAccounts@0", "GNOME Online Accounts"),
            ("user-service:snap.firmware-updater.firmware-notifier", "Firmware Notifier"),
            ("service:snap.docker.dockerd", "Docker"),
            ("program:@openai/codex", "Codex"),
            ("program:@playwright/mcp", "Playwright"),
            ("image:docker.io/library/postgres", "PostgreSQL"),
            ("image:portainer/portainer-ce", "Portainer"),
            ("image:mcr.microsoft.com/mssql/server", "SQL Server"),
        ] {
            assert_eq!(name(id).as_deref(), Some(wanted), "{id}");
        }
    }

    #[test]
    fn a_name_that_could_be_anything_is_left_alone() {
        for id in [
            "program:server",
            "program:desktop",
            "program:shell",
            "program:main",
            // The end of a script is a file type, not a program.
            "program:index.php",
            "program:deploy.fish",
            "program:my.node",
            "image:acme/server",
            "image:ghcr.io/acme/shop.php",
            "desktop:com.example.Editor",
            "desktop:org.example.Go",
            "service:my-nginx",
            "kernel",
            "program:",
            "program:@",
            "program:3.12",
        ] {
            assert_eq!(name(id), None, "{id}");
        }
    }

    #[test]
    fn the_same_word_can_be_two_programs() {
        let what = |id: &str| find(id, Text::of("en")).unwrap().what;
        assert_eq!(what("program:ssh"), "Terminal on another computer");
        assert_eq!(what("service:ssh"), "Terminal access to this computer");
        assert_eq!(what("service:ssh@2-10.0.0.5:22-10.0.0.9:51234"), what("service:ssh"), "one for each connection");
        assert_eq!(name("service:ssh@2-10.0.0.5:22-10.0.0.9:51234").unwrap(), "SSH");
        assert_ne!(what("service:docker"), what("program:docker"));
        assert_eq!(what("user-service:docker"), what("service:docker"), "without root");
        assert_ne!(what("service:rustdesk"), what("desktop:rustdesk"));
    }

    #[test]
    fn it_speaks_every_language_of_the_screen() {
        let what = |tag: &str| find("service:nginx", Text::of(tag)).unwrap().what;
        assert_eq!(
            (what("en"), what("pt-BR"), what("es")),
            ("Web server".into(), "Servidor web".into(), "Servidor web".into())
        );
        assert_eq!(find("program:tmux", Text::of("es")).unwrap().on_close, MULTIPLEXER.es.1);
    }

    /// The text is not enough: nobody reads it before every `k`.
    #[test]
    fn what_ends_the_session_cannot_be_closed() {
        let ends = [DESKTOP, WINDOWS, SESSION, LOGIN_SCREEN].map(|entry| entry.en.1);
        for entry in ENTRIES.iter().filter(|entry| ends.contains(&entry.en.1)) {
            // Without the kind, and cut as the kernel cuts the names of processes.
            let mut names =
                entry.ids.iter().map(|id| id.rsplit(':').next().unwrap()).map(|id| id.get(..15).unwrap_or(id));
            let vital = names.any(|id| VITAL.iter().chain(&DESKTOPS).any(|name| name.eq_ignore_ascii_case(id)));
            assert!(vital, "{:?} says that the session ends", entry.ids);
        }
    }

    /// One wrong letter in an id, and the entry is never seen.
    #[test]
    fn every_id_is_found_and_every_text_is_short() {
        let mut seen = std::collections::HashSet::new();
        for entry in ENTRIES {
            assert!(!entry.ids.is_empty() && entry.name.chars().count() <= 28, "{:?}", entry.ids);
            for id in entry.ids {
                assert!(seen.insert(id), "{id} is there twice");
                assert_eq!(*id, id.to_lowercase(), "{id}");
                let full = if id.contains(':') { id.to_string() } else { format!("program:{id}") };
                let found = find(&full, Text::of("en")).unwrap_or_else(|| panic!("{id} is never found"));
                assert_eq!((found.name.as_str(), found.what.as_str()), (entry.name, entry.en.0), "{id}");
            }
            for (what, on_close) in [entry.en, entry.pt, entry.es] {
                assert!((4..=34).contains(&what.chars().count()) && !what.ends_with('.'), "{what}");
                assert!((4..=100).contains(&on_close.chars().count()) && on_close.ends_with('.'), "{on_close}");
            }
        }
    }
}
