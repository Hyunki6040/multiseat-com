<p align="center"><img src="docs/images/banner.png" alt="multiseatcom: alternativa a ASTER gratis y de código abierto, una PC para dos personas" width="800"></p>

<h1 align="center">multiseatcom</h1>

<p align="center"><b>Dos usuarios en una PC al mismo tiempo. La alternativa a ASTER gratis y de código abierto.</b></p>

<p align="center"><a href="https://github.com/Hyunki6040/multiseat-com/releases/latest/download/multiseat-com.exe"><b>Descargar</b></a> · <a href="#instalación">Instalación</a> · <a href="#lo-que-no-puede-hacer">Límites</a> · <a href="ROADMAP.md">Planes</a></p>

<p align="center"><a href="README.md">English</a> · <a href="README.ko.md">한국어</a> · <a href="README.ja.md">日本語</a> · <a href="README.ru.md">Русский</a> · Español</p>

multiseatcom es un programa multiseat gratis y de código abierto con el que dos personas usan una misma PC con Windows al mismo tiempo. Conecte un segundo monitor, teclado y ratón, y la segunda persona tendrá su propio escritorio con su propia cuenta de Windows. Para dos puestos es una alternativa al programa comercial ASTER. Licencia MIT.

Y no, no es un sitio web. El dinero del `.com` se fue en un segundo ratón.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/es_dark.png">
  <img src="docs/images/es_light.png" alt="Ventana de multiseatcom: monitores, teclados, ratones y altavoces repartidos entre PC 1 y PC 2" width="760">
</picture>

## ¿Le suena?

- **Su hermano pequeño dijo «una partida más».** Hace tres horas. Dele su propio puesto y llámelo diplomacia.
- **La persona nueva empieza hoy, su PC llega el mes que viene.** Hay una torre y dos monitores. Bienvenida, cuidado con los cables.
- **Alguien usó su PC «solo un momentito».** Ya no están sus 47 pestañas. Cuentas separadas, pestañas separadas, mismo matrimonio.
- **Lee el correo con 16 núcleos.** La mitad no notará que se muda alguien más.

## Qué incluye

Todo lo de esta tabla es gratis y lo seguirá siendo.

| Función | Qué hace |
|---|---|
| Duplicar, Extender, Dos personas | Se cambia con un botón |
| Arrastrar y soltar | Lleve la tarjeta de un monitor, teclado o ratón al otro lado |
| Un altavoz por persona | O un par para dos: izquierdo para usted, derecho para el otro |
| Un volumen por persona | 0 es silencio. No preguntamos para quién |
| Portapapeles compartido, si quiere | Apagado, nadie ve lo que copia el otro |
| Tres perfiles | Entre semana, fin de semana, tregua |
| Recuperación de emergencia | `Ctrl+Alt+Shift+F12` devuelve todo a PC 1 |
| Actualizaciones reversibles | Si la versión nueva no funciona, vuelve la anterior |

## Instalación

**Necesita:** Windows 11 de 64 bits, dos monitores, dos teclados y dos ratones (los de la segunda persona, por USB) y una segunda cuenta de Windows con contraseña. Solo con PIN no funciona.

1. Descargue [multiseat-com.exe](https://github.com/Hyunki6040/multiseat-com/releases/latest/download/multiseat-com.exe) y ejecútelo. Aún no tiene firma digital, así que SmartScreen puede avisar. También puede [compilarlo](CONTRIBUTING.md#build).
2. Pulse **Definir cuenta PC 2** y escriba la cuenta y la contraseña de la segunda persona.
3. Pulse **Instalar servicio**. Windows pide permiso de administrador una vez.
4. Elija **Dos personas** y arrastre los dispositivos de la segunda persona a PC 2.
5. Ponga el botón de arriba a la derecha en **Encendido** y pulse **Aplicar**.

La ventana usa el idioma de Windows: español, inglés, coreano, japonés o ruso. Para quitar el programa, ejecute en PowerShell como administrador:

```powershell
& "$env:ProgramFiles\multiseat-com\multiseat-com.exe" remove
```

## Lo que no puede hacer

Léalo antes de instalar. Nos ahorra tiempo a todos.

- **Dos personas, no tres.** Windows permite una sola [sesión secundaria](https://learn.microsoft.com/en-us/windows/win32/termserv/child-sessions) activa. Para tres o más, ASTER es lo suyo.
- **En PC 2 no funcionan teclados ni ratones Bluetooth.** Use cable o receptor USB.
- **El rendimiento en juegos aún no está medido.** La imagen de PC 2 pasa por el Escritorio remoto de Windows. Los juegos con anti-cheat no están probados y pueden negarse a abrir.
- **Steam se ejecuta una sola vez por PC.** PC 2 necesita [su propia copia](docs/es/one-pc-two-people.md#dos-cuentas-de-steam-en-una-pc).
- **Para separar el sonido** hace falta el altavoz virtual «Steam Streaming Speakers», que viene con Steam.
- **PC 2 termina cuando PC 1 cierra sesión.** Así conservan el poder los hermanos mayores.
- Se hizo y se usó en una sola PC con Windows 11 Pro. Windows 11 Home y Windows 10 no están probados.

## Preguntas frecuentes

### ¿Pueden dos personas usar una PC al mismo tiempo?

Sí. Conecte otro monitor, teclado y ratón e instale multiseatcom. Cada persona entra con su cuenta de Windows y trabaja en su propio escritorio. Paso a paso: [dos usuarios en una PC](docs/es/one-pc-two-people.md).

### ¿Hay una alternativa gratis a ASTER?

Sí. multiseatcom es gratis y de código abierto con licencia MIT, en casa y en el trabajo. Es para dos personas; ASTER llega a 12. [Comparación completa](docs/es/aster-alternative.md).

### ¿De verdad es gratis?

Sí. Más adelante habrá una versión de pago con suscripción mensual, pero todo lo que existe hoy se queda en la gratuita. Vea los [planes](ROADMAP.md).

### ¿Lo permite mi licencia de Windows?

Las sesiones secundarias son una función documentada de Windows. Si el uso simultáneo por dos personas encaja en su licencia de Windows es otra cuestión. En una empresa, pregunte a quien lleve las licencias.

## Deje una estrella

Si volvió la paz a casa, [deje una estrella](https://github.com/Hyunki6040/multiseat-com). Así lo encontrarán los próximos hermanos.

Si algo falla, pulse **Copiar diagnóstico** en Ajustes y [abra un issue](https://github.com/Hyunki6040/multiseat-com/issues/new/choose). También puede corregir la traducción. Para código, empiece por [CONTRIBUTING](CONTRIBUTING.md).

---

ASTER es una marca de su propietario. multiseatcom no tiene relación con ASTER ni con Microsoft. [Licencia MIT](LICENSE).
