import styles from './Card.module.css';

export const Card = ({ label }: { label: string }) => <div className={styles.tile} title={label}>{label}</div>;

export const Badge = () => <span className={styles.badge}>new</span>;
